package io.github.dhruv1110.ondeviceguard

/** Transport preflight only. Rust remains authoritative for validation and detection. */
fun GuardEngine.captureText(text: String): TextSnapshot {
    val limit = maxInputBytes().toInt()
    if (text.length > limit) throw GuardException.InputTooLarge()
    var bytes = 0
    var index = 0
    while (index < text.length) {
        val unit = text[index].code
        bytes += when {
            unit < 0x80 -> 1
            unit < 0x800 -> 2
            unit in 0xd800..0xdbff -> {
                if (index + 1 >= text.length || text[index + 1].code !in 0xdc00..0xdfff) {
                    throw GuardException.InvalidEncoding()
                }
                index += 1
                4
            }
            unit in 0xdc00..0xdfff -> throw GuardException.InvalidEncoding()
            else -> 3
        }
        if (bytes > limit) throw GuardException.InputTooLarge()
        index += 1
    }
    return captureUtf16(text.map { it.code.toUShort() })
}
