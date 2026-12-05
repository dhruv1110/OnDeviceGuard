"""Simulator qualification chooses an available iOS runtime, never a device."""

import unittest

from ios_integration import runtime_identifier


class IosRuntimeTests(unittest.TestCase):
    def test_numeric_version_order_ignores_unavailable_and_other_platforms(self):
        def runtime(platform, version, available=True):
            return {
                "identifier": "com.apple.CoreSimulator.SimRuntime." + platform + "-" + version,
                "version": version,
                "isAvailable": available,
            }

        selected = runtime_identifier(
            [
                runtime("iOS", "27.9"),
                runtime("iOS", "27.10"),
                runtime("iOS", "28.0", False),
                runtime("tvOS", "30.0"),
            ]
        )
        self.assertTrue(selected.endswith("iOS-27.10"))

    def test_missing_available_ios_runtime_stays_blocked(self):
        with self.assertRaisesRegex(ValueError, "available iOS simulator"):
            runtime_identifier([])


if __name__ == "__main__":
    unittest.main()
