part of '../ondevice_guard.dart';

/// Fixed content-free error categories returned by OnDeviceGuard.
enum GuardErrorCode {
  invalidConfiguration,
  invalidPolicy,
  invalidRegex,
  unsupportedCapability,
  invalidEncoding,
  inputTooLarge,
  resourceLimit,
  busy,
  closed,
  invalidReference,
  releasedReference,
  artifactUnavailable,
  internalFailure,
  canceled,
}

/// Content-free SDK exception carrying a fixed error category and an optional
/// fixed camelCase structural reason token. Never contains user text, regex
/// patterns, allowlist entries, or caller labels.
final class GuardException implements Exception {
  /// Constructs a local error with an optional structural reason token.
  const GuardException(this.code, {this.reason});

  /// Coarse error category.
  final GuardErrorCode code;

  /// Optional fixed content-free camelCase structural reason token.
  final String? reason;

  @override
  String toString() => reason == null
      ? 'GuardException(${code.name})'
      : 'GuardException(${code.name}, reason: $reason)';

  @override
  bool operator ==(Object other) =>
      identical(this, other) ||
      other is GuardException && code == other.code && reason == other.reason;

  @override
  int get hashCode => Object.hash(code, reason);
}

GuardErrorCode _parseErrorCode(String code) => switch (code) {
  'InvalidConfiguration' => GuardErrorCode.invalidConfiguration,
  'InvalidPolicy' => GuardErrorCode.invalidPolicy,
  'InvalidRegex' => GuardErrorCode.invalidRegex,
  'UnsupportedCapability' => GuardErrorCode.unsupportedCapability,
  'InvalidEncoding' => GuardErrorCode.invalidEncoding,
  'InputTooLarge' => GuardErrorCode.inputTooLarge,
  'ResourceLimit' => GuardErrorCode.resourceLimit,
  'Busy' => GuardErrorCode.busy,
  'Closed' => GuardErrorCode.closed,
  'InvalidReference' => GuardErrorCode.invalidReference,
  'ReleasedReference' => GuardErrorCode.releasedReference,
  'ArtifactUnavailable' => GuardErrorCode.artifactUnavailable,
  'Canceled' => GuardErrorCode.canceled,
  _ => GuardErrorCode.internalFailure,
};

GuardException _mapGuardError(Object error) {
  if (error is GuardException) return error;
  if (error is PlatformException) {
    final detail = error.details;
    return GuardException(
      _parseErrorCode(error.code),
      reason: detail is String && detail.isNotEmpty ? detail : null,
    );
  }
  return const GuardException(GuardErrorCode.internalFailure);
}

Future<T> _guardCall<T>(Future<T> Function() run) async {
  try {
    return await run();
  } catch (error) {
    throw _mapGuardError(error);
  }
}

/// Single-pass UTF-16 unpaired-surrogate validator and UTF-8 byte counter.
/// Rejects unpaired surrogates with [GuardErrorCode.invalidEncoding] and
/// oversized inputs with [GuardErrorCode.inputTooLarge].
int _validateUtf16AndCountUtf8Bytes(String text, int maxBytes) {
  if (text.length > maxBytes) {
    throw const GuardException(GuardErrorCode.inputTooLarge);
  }
  var bytes = 0;
  for (var i = 0; i < text.length; i++) {
    final unit = text.codeUnitAt(i);
    if (unit < 0x80) {
      bytes += 1;
    } else if (unit < 0x800) {
      bytes += 2;
    } else if (unit >= 0xD800 && unit <= 0xDBFF) {
      if (i + 1 >= text.length) {
        throw const GuardException(GuardErrorCode.invalidEncoding);
      }
      final low = text.codeUnitAt(i + 1);
      if (low < 0xDC00 || low > 0xDFFF) {
        throw const GuardException(GuardErrorCode.invalidEncoding);
      }
      i += 1;
      bytes += 4;
    } else if (unit >= 0xDC00 && unit <= 0xDFFF) {
      throw const GuardException(GuardErrorCode.invalidEncoding);
    } else {
      bytes += 3;
    }
    if (bytes > maxBytes) {
      throw const GuardException(GuardErrorCode.inputTooLarge);
    }
  }
  return bytes;
}
