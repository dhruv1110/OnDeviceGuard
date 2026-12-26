# App-owned LiteRT-LM model

Use this option if your app can install its own model and run fully offline.
OnDeviceGuard does not include LiteRT-LM, obtain model licenses or manage
downloads. Check the runtime's compatibility with the target device first.

1. Select a model supported by your pinned runtime from the
   [LiteRT-LM project](https://github.com/google-ai-edge/LiteRT-LM).
   Follow the [private installation checklist](../LOCAL_AI.md#try-a-pinned-gguf-on-a-development-mac)
   with your own URL and digest. LiteRT-LM expects a compatible `.litertlm`
   artifact. A MediaPipe Tasks `.task` or llama.cpp GGUF needs a different runtime.
2. Follow the [Kotlin setup](https://github.com/google-ai-edge/LiteRT-LM/blob/main/docs/api/kotlin/getting_started.md).
   Pin a compatible `com.google.ai.edge.litertlm:litertlm-android` release
   in your app module. Match its Kotlin compiler requirements.
3. Initialize a single engine on a background dispatcher during setup and
   open a clean conversation for each classification. Keep generation
   bounded, disable tools, and discard conversation state after each call.
   Measure memory headroom per device and model. A single fixed RAM check
   cannot guarantee the OS will keep the process alive.

```kotlin
import com.google.ai.edge.litertlm.Engine
import com.google.ai.edge.litertlm.EngineConfig

// Run off the main thread. The path points to the reviewed private file.
fun loadEngine(path: String): Engine {
    val engine = Engine(EngineConfig(modelPath = path))
    try {
        engine.initialize()
        return engine
    } catch (failure: Throwable) {
        engine.close()
        throw failure
    }
}
```

Use the [Kotlin callback](../LOCAL_AI.md#kotlin) with the strict-local
profile. Supply the two-label task described in the
[Android recipe](android-mlkit-genai.md#connect-the-two-category-callback),
pass the isolated payload, check completion, and feed the final text to
`decodeFlags`. The built-in safety policy may refuse some requests. Return
a typed failure on refusal, cancellation, truncation or memory pressure.
Close conversations before closing the engine.

For Flutter, bridge that same operation with an app-owned plugin or channel.
Return two required boolean fields or a closed failure code. Never return
native exception strings. Keep a separate adapter per target when their
privacy profiles differ. No provider-specific mobile runtime is tested by
the SDK's simulated adapter labs.
