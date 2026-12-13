package io.github.dhruv1110.ondeviceguard

/** Content-free developer notice. The Android provider supplies the host's debug flag. */
object OnDeviceGuardDeveloperNotice {
    @Volatile private var debugEnabled = false
    private var output: (String) -> Unit = {}

    internal fun configure(debuggable: Boolean, sink: (String) -> Unit) {
        output = sink
        debugEnabled = debuggable
    }

    /** False also suppresses Flutter profile builds; it never consumes the once-only claim. */
    fun showIfDebug(debugMode: Boolean) {
        if (!debugMode || !debugEnabled) return
        val notice = takeDeveloperNotice(true) ?: return
        try {
            output(notice)
        } catch (_: Exception) {
            // Logging must never turn successful initialization into failure.
        }
    }
}
