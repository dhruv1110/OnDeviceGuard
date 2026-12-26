//! Optional local classifier. Only a singleton prediction set for every requested
//! category can finish a job here. All other cases use the existing adapter path.
use crate::SemanticCategory;
use serde::{Deserialize, Serialize};
use std::fmt;
use zeroize::Zeroizing;

/// Opaque, caller-owned JSON from the offline trainer. Parsing occurs once at
/// plan validation. Debug output deliberately omits all parameters.
#[derive(Clone, PartialEq, Deserialize, Serialize)]
#[serde(transparent)]
pub struct CompactModel(String);

impl fmt::Debug for CompactModel {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("CompactModel")
    }
}

impl CompactModel {
    /// Wrap a local model for validation by the policy compiler.
    pub fn new(document: String) -> Self {
        Self(document)
    }

    pub(crate) fn compile_and_clear(
        &mut self,
        categories: &[SemanticCategory],
    ) -> Option<Classifier> {
        let document = Zeroizing::new(std::mem::take(&mut self.0));
        if document.len() > 262_144 {
            return None;
        }
        let m: Model = serde_json::from_str(&document).ok()?;
        drop(document);
        if m.version != 1
            || m.delegate != "rustCpu"
            || !(0.0 < m.alpha && m.alpha < 1.0)
            || m.heads.len() != categories.len()
            || !(64..=4096).contains(&m.width)
            || !m.width.is_power_of_two()
        {
            return None;
        }
        let mut heads = Vec::new();
        for (h, &category) in m.heads.into_iter().zip(categories) {
            if h.category != category || !h.bias.is_finite() || h.bias.abs() > 65504.0 {
                return None;
            }
            let weights = h.weights.validate(m.width)?;
            heads.push(Head {
                category,
                weights,
                bias: h.bias,
                safe: quantile(h.safe, m.alpha)?,
                unsafe_cut: quantile(h.flagged, m.alpha)?,
            });
        }
        Some(Classifier {
            width: m.width,
            heads,
        })
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Model {
    version: u8,
    delegate: String,
    width: usize,
    alpha: f64,
    heads: Vec<Parameters>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Parameters {
    category: SemanticCategory,
    weights: Weights,
    bias: f64,
    // Nonconformity measured on held-out examples after quantization.
    safe: Vec<f64>,
    flagged: Vec<f64>,
}

#[derive(Deserialize)]
#[serde(tag = "format", rename_all = "lowercase", deny_unknown_fields)]
enum Weights {
    Int8 { scale: f64, values: Vec<i8> },
    Fp16 { bits: Vec<u16> },
}

impl Weights {
    fn validate(mut self, width: usize) -> Option<CompiledWeights> {
        let valid = match &self {
            Self::Int8 { scale, values } => {
                *scale > 0.0 && *scale <= 512.0 && values.len() == width
            }
            Self::Fp16 { bits } => bits.len() == width && bits.iter().all(|&v| half(v).is_some()),
        };
        if !valid {
            return None;
        }
        let mask = match &mut self {
            Self::Int8 { values, .. } => compact(values),
            Self::Fp16 { bits } => compact(bits),
        };
        Some(CompiledWeights { values: self, mask })
    }
}

// Keep the wire format and dense heads unchanged. A mask bit denotes a stored
// coefficient. Silently dropping even a small nonzero would break calibration.
fn compact<T: Default + PartialEq>(weights: &mut Vec<T>) -> Option<Box<[u64]>> {
    let count = weights.iter().filter(|v| **v != T::default()).count();
    if (weights.len() - count) * size_of::<T>() <= weights.len() / 8 {
        return None;
    }
    let mut mask = vec![0u64; weights.len() / 64];
    let mut index = 0;
    weights.retain(|v| {
        let keep = *v != T::default();
        if keep {
            mask[index / 64] |= 1 << (index % 64);
        }
        index += 1;
        keep
    });
    weights.shrink_to_fit();
    Some(mask.into_boxed_slice())
}

struct CompiledWeights {
    values: Weights,
    mask: Option<Box<[u64]>>,
}

impl CompiledWeights {
    // Decode only active weights, in exactly the order used during calibration.
    fn logit(&self, bias: f64, active: &[u64]) -> Option<f64> {
        let mut sum = bias;
        let mut base = 0;
        for (word_index, &word) in active.iter().enumerate() {
            let mask = match &self.mask {
                Some(words) => *words.get(word_index)?,
                None => u64::MAX,
            };
            let mut remaining = word & mask;
            while remaining != 0 {
                // Count stored coefficients below the active bit within this word.
                let lower = (1u64 << remaining.trailing_zeros()) - 1;
                let index = base + (mask & lower).count_ones() as usize;
                sum += match &self.values {
                    Weights::Int8 { scale, values } => f64::from(*values.get(index)?) * scale,
                    Weights::Fp16 { bits } => half(*bits.get(index)?)?,
                };
                remaining &= remaining - 1;
            }
            base += mask.count_ones() as usize;
        }
        Some(sum)
    }
}

fn half(bits: u16) -> Option<f64> {
    let sign = if bits & 0x8000 == 0 { 1.0 } else { -1.0 };
    let mantissa = f64::from(bits & 1023);
    match (bits >> 10) & 31 {
        31 => None,
        0 => Some(sign * mantissa * 2f64.powi(-24)),
        e => Some(sign * (1024.0 + mantissa) * 2f64.powi(i32::from(e) - 25)),
    }
}

// Split conformal, conditional on the label. No interpolation or rounding
// down. The n+1 order statistic includes the label for every finite score.
fn quantile(mut scores: Vec<f64>, alpha: f64) -> Option<f64> {
    if !(1..=4096).contains(&scores.len()) || scores.iter().any(|v| !(0.0..=1.0).contains(v)) {
        return None;
    }
    let rank = (((scores.len() + 1) as f64 * (1.0 - alpha)).ceil() as usize).max(1);
    scores.sort_unstable_by(f64::total_cmp);
    Some(scores.get(rank - 1).copied().unwrap_or(1.0))
}

struct Head {
    category: SemanticCategory,
    weights: CompiledWeights,
    bias: f64,
    safe: f64,
    unsafe_cut: f64,
}

pub(crate) struct Classifier {
    width: usize,
    heads: Vec<Head>,
}

impl Classifier {
    pub(crate) fn classify(&self, text: &str) -> Option<Vec<SemanticCategory>> {
        // Binary byte trigrams. Iterate features in index order for reproducible
        // floating point accumulation on the reference delegate.
        if text.len() < 3 {
            return None;
        }
        // Model validation caps width at 4096. Avoid a heap allocation on
        // every evaluation and erase all scratch words on every return path.
        let mut scratch = Zeroizing::new([0u64; 4096 / 64]);
        let active = &mut scratch[..self.width / 64];
        for chunk in text.as_bytes().windows(3) {
            let hash = chunk.iter().fold(2166136261u32, |h, b| {
                (h ^ u32::from(b.to_ascii_lowercase())).wrapping_mul(16777619)
            });
            let index = hash as usize & (self.width - 1);
            active[index / 64] |= 1u64 << (index % 64);
        }
        let mut flagged = Vec::new();
        for h in &self.heads {
            let logit = h.weights.logit(h.bias, active)?;
            let p = 1.0 / (1.0 + (-logit.clamp(-40.0, 40.0)).exp());
            // Expand ties conservatively to cover serialization/libm roundoff.
            match (p <= h.safe + 1e-10, 1.0 - p <= h.unsafe_cut + 1e-10) {
                (true, false) => (),
                (false, true) => flagged.push(h.category),
                _ => return None,
            }
        }
        Some(flagged)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compilation_releases_serialized_model_even_on_failure() {
        let document = serde_json::json!({
            "version": 1, "delegate": "rustCpu", "alpha": 0.5, "width": 64,
            "heads": [{"category": "promptInjection", "bias": 0.0,
                       "weights": {"format": "int8", "scale": 0.1, "values": vec![0; 64]},
                       "safe": [0.1, 0.2], "flagged": [0.1, 0.2]}]
        });
        for (raw, valid) in [(document.to_string(), true), ("{".into(), false)] {
            let mut model = CompactModel::new(raw);
            assert_eq!(format!("{model:?}"), "CompactModel");
            let compiled = model.compile_and_clear(&[SemanticCategory::PromptInjection]);
            assert_eq!(compiled.is_some(), valid);
            assert_eq!(model.0.capacity(), 0);
        }
    }
    #[test]
    fn packed_weights_match_dense_reference_across_bit_boundaries() {
        for width in [64, 128, 1024, 4096] {
            let mut active = vec![0u64; width / 64];
            let values: Vec<i8> = (0..width).map(|i| (i % 255) as i8).collect();
            let bits: Vec<u16> = (0..width).map(|i| [0xbc00, 1, 0x4000][i % 3]).collect();
            let (mut expected_int, mut expected_half) = (0.25, 0.25);
            for i in 0..width {
                if i % 7 == 0 || matches!(i % 64, 0 | 63) {
                    active[i / 64] |= 1u64 << (i % 64);
                    expected_int += f64::from(values[i]) * 0.003;
                    expected_half += half(bits[i]).unwrap();
                }
            }
            for (weights, expected) in [
                (
                    Weights::Int8 {
                        scale: 0.003,
                        values,
                    },
                    expected_int,
                ),
                (Weights::Fp16 { bits }, expected_half),
            ] {
                assert_eq!(
                    weights.validate(width).unwrap().logit(0.25, &active),
                    Some(expected)
                );
            }
        }
        let mut bits = vec![0; 64];
        bits[63] = 0x7c00;
        assert!(Weights::Fp16 { bits }.validate(64).is_none());
    }

    #[test]
    fn sparse_storage_preserves_index_order_empty_words_and_subnormals() {
        let mut values = vec![0; 256];
        let mut bits = vec![0; 256];
        for i in [0, 63, 64, 75, 192, 255] {
            values[i] = -2;
            bits[i] = 1;
        }
        let a = Weights::Int8 {
            scale: 0.25,
            values,
        }
        .validate(256)
        .unwrap();
        let b = Weights::Fp16 { bits }.validate(256).unwrap();
        assert!(a.mask.is_some() && b.mask.is_some());
        for i in 0..256 {
            let mut active = [0u64; 4];
            active[i / 64] |= 1 << (i % 64);
            let present = matches!(i, 0 | 63 | 64 | 75 | 192 | 255);
            assert_eq!(
                a.logit(0.0, &active),
                Some(if present { -0.5 } else { 0.0 })
            );
            assert_eq!(
                b.logit(0.0, &active),
                Some(if present { 2f64.powi(-24) } else { 0.0 })
            );
        }
        let empty = Weights::Fp16 { bits: vec![0; 64] }.validate(64).unwrap();
        assert_eq!(empty.logit(-1.0, &[u64::MAX]), Some(-1.0));
    }

    #[test]
    fn quantiles_and_binary16_edges() {
        assert_eq!(quantile(vec![0.1; 8], 0.1), Some(1.0));
        assert_eq!(quantile(vec![0.2, 0.1, 0.3], 0.5), Some(0.2));
        assert_eq!(quantile(vec![-0.1], 0.1), None);
        assert_eq!(half(0x3c00), Some(1.0));
        assert_eq!(half(0xbc00), Some(-1.0));
        assert_eq!(half(1), Some(2f64.powi(-24)));
        assert_eq!(half(0x7c00), None);
        assert_eq!(half(0x7e00), None);
    }
}
