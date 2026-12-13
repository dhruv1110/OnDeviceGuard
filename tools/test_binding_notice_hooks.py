"""Check that constructor instrumentation fails closed when UniFFI output drifts."""

import unittest

from binding_notice_hooks import constructor_hooks

SWIFT = """public convenience init(limits: Limits?)throws  {
    uniffi_ondevice_guard_fn_constructor_guardengine_new()
    self.init(unsafeFromHandle: handle)
}
UNCHANGED_SWIFT
"""
KOTLIN = """    constructor(`limits`: Limits?) :
    uniffi_ondevice_guard_fn_constructor_guardengine_new()
    )

    protected val handle: Long
UNCHANGED_KOTLIN
"""


class NoticeHookTests(unittest.TestCase):
    def test_only_engine_constructor_is_instrumented(self):
        swift, kotlin = constructor_hooks(SWIFT, KOTLIN)
        self.assertIn("#if DEBUG", swift)
        self.assertIn("showDeveloperNotice: Bool = true", swift)
        self.assertLess(swift.index("self.init("), swift.index("takeDeveloperNotice("))
        self.assertIn("@JvmOverloads", kotlin)
        self.assertIn("showIfDebug(showDeveloperNotice)", kotlin)
        self.assertTrue(swift.endswith("UNCHANGED_SWIFT\n"))
        self.assertTrue(kotlin.endswith("UNCHANGED_KOTLIN\n"))

    def test_generator_signature_or_target_drift_is_rejected(self):
        for swift, kotlin in [
            (SWIFT.replace("init(limits:", "init(options:"), KOTLIN),
            (SWIFT, KOTLIN + KOTLIN),
            (SWIFT.replace("constructor_guardengine_new", "constructor_other_new"), KOTLIN),
            (SWIFT, KOTLIN.replace("constructor_guardengine_new", "constructor_other_new")),
        ]:
            with self.subTest(swift=swift, kotlin=kotlin), self.assertRaises(ValueError):
                constructor_hooks(swift, kotlin)


if __name__ == "__main__":
    unittest.main()
