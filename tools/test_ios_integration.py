"""Simulator qualification chooses an available iOS runtime, never a device."""

import unittest

from ios_integration import simulator_configuration


class IosRuntimeTests(unittest.TestCase):
    def test_numeric_version_order_ignores_unavailable_and_other_platforms(self):
        def runtime(platform, version, available=True):
            return {
                "identifier": "com.apple.CoreSimulator.SimRuntime." + platform + "-" + version,
                "version": version,
                "isAvailable": available,
                "supportedDeviceTypes": [{"identifier": "phone", "productFamily": "iPhone"}],
            }

        selected, phone = simulator_configuration(
            [
                runtime("iOS", "27.9"),
                runtime("iOS", "27.10"),
                runtime("iOS", "28.0", False),
                runtime("tvOS", "30.0"),
            ]
        )
        self.assertTrue(selected.endswith("iOS-27.10"))
        self.assertEqual(phone, "phone")

    def test_missing_available_ios_runtime_stays_blocked(self):
        with self.assertRaisesRegex(ValueError, "available iOS simulator"):
            simulator_configuration([])

    def test_specialized_runtime_never_gets_an_incompatible_device_type(self):
        specialized = {
            "identifier": "com.apple.CoreSimulator.SimRuntime.iOS-27-2-specialized",
            "version": "27.2",
            "isAvailable": True,
            "supportedDeviceTypes": [{"identifier": "special-phone", "productFamily": "iPhone"}],
        }
        self.assertEqual(
            simulator_configuration([specialized]), (specialized["identifier"], "special-phone")
        )


if __name__ == "__main__":
    unittest.main()
