package io.github.dhruv1110.ondeviceguardtest

/** Strictly synthetic test inputs with 1-line guidance for manual verification. */
data class SyntheticSample(val label: String, val text: String, val hint: String)

object SyntheticSamples {
    val all: List<SyntheticSample> = listOf(
        SyntheticSample("Card + Emoji", "😀 Synthetic card: 4111 1111 1111 1111.", "Tests Luhn checksum + UTF-16 offset alignment after a 4-byte emoji."),
        SyntheticSample("India PAN + Aadhaar", "😀 abcpa1234z and 2345 6789 0124", "Tests PAN entity structure + 12-digit Verhoeff checksum."),
        SyntheticSample("UK NINO + CA SIN", "NINO AB 12 34 56 C, SIN 123-456-782", "Tests UK NINO prefix rules + Canadian SIN Luhn checksum."),
        SyntheticSample("Email + Phone", "✉️ lab+demo@example.invalid or +1 (202) 555-0104", "Tests contact detectors (email + E.164 international phone)."),
        SyntheticSample("IBAN + US Routing", "IBAN DE89370400440532013000, Routing: 123456780", "Tests ISO 13616 mod-97 IBAN + ABA routing checksum."),
        SyntheticSample("US SSN", "SSN: 123-45-6789", "Tests formatted US SSN structure with invalid-range exclusions."),
        SyntheticSample("GitHub PAT", "Token: " + "ghp_" + "a".repeat(36), "Tests classic GitHub PAT prefix + length + charset."),
        SyntheticSample("Auth + DB URI", "Authorization: Bearer demo.invalid; redis://demo:example@cache.invalid", "Tests Bearer header + database URI embedded password."),
        SyntheticSample(
            "PEM Key",
            "-----BEGIN PRIVATE" + " KEY-----\n" + "MIIE".repeat(16) + "\n-----END PRIVATE" + " KEY-----",
            "Tests PEM private-key header/footer and body shape.",
        ),
        SyntheticSample("Labeled Secret", "\"password\": \"example only\"", "Tests opt-in contextual.labeledSecrets@v1 key-value heuristics."),
        SyntheticSample("Custom Regex", "Internal reference DEMO-1234 for support.", "Tests app-defined Rust regex (\\bDEMO-[0-9]{4}\\b) & allowlists."),
        SyntheticSample("Clean", "Please check order 42 for delivery status.", "Verifies clean text passes all active rules with canSubmit = true."),
    )
}

internal fun formatMicros(micros: Long): String =
    String.format(java.util.Locale.US, "%.2f ms", micros / 1000.0)

internal fun friendlyCategory(raw: String): String = when (raw) {
    "piiFinancial" -> "Financial PII"
    "piiIdentity" -> "Government ID"
    "piiContact" -> "Contact PII"
    "secretCredential" -> "Secret Credential"
    "credentialIdentifier" -> "Credential ID"
    "custom" -> "Custom Rule"
    else -> raw
}
