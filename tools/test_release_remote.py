"""Remote qualification requires the exact commit, CI jobs, and downloaded bytes."""

import http.client
import io
import unittest
import urllib.error

from release_remote import NATIVE_JOBS, REPOSITORY, verify_remote


class RemoteReleaseTests(unittest.TestCase):
    def setUp(self):
        self.commit = "a" * 40
        self.asset = {
            "name": "OnDeviceGuardFFI-0.1.0-beta.1.xcframework.zip",
            "bytes": 100,
            "sha256": "b" * 64,
        }
        self.url = (
            f"https://github.com/{REPOSITORY}/releases/download/v0.1.0-beta.1/{self.asset['name']}"
        )
        self.jobs = [
            {"name": name, "conclusion": "success"}
            for name in ("core", "flutter-source", *NATIVE_JOBS)
        ]
        self.reference = {"type": "commit", "sha": self.commit}
        self.release = {
            "draft": False,
            "assets": [{"name": self.asset["name"], "size": 100, "browser_download_url": self.url}],
        }

    def fetch(self, path):
        if path.startswith("/actions/workflows/"):
            return {
                "workflow_runs": [
                    {
                        "id": 1,
                        "head_sha": self.commit,
                        "event": "workflow_dispatch",
                        "html_url": "https://github.com/example/run/1",
                    }
                ]
            }
        if path.startswith("/actions/runs/"):
            return {"jobs": self.jobs}
        if path.startswith("/git/ref/"):
            return {"object": self.reference}
        if path.startswith("/releases/tags/"):
            return self.release
        raise AssertionError(path)

    def verify(self, **overrides):
        options = {"fetch": self.fetch, "digest": lambda url, size: self.asset["sha256"]}
        return verify_remote("0.1.0-beta.1", self.commit, self.asset, **{**options, **overrides})

    def test_exact_remote_source_ci_and_asset_pass(self):
        self.assertTrue(all(check["passed"] for check in self.verify().values()))

    def test_pinned_candidate_run_does_not_wait_for_new_tag_source_ci(self):
        seen = []

        def pinned(path):
            seen.append(path)
            if path == "/actions/runs/42":
                return dict(
                    id=42,
                    run_attempt=2,
                    head_sha=self.commit,
                    event="workflow_dispatch",
                    path=".github/workflows/ci.yml",
                    status="completed",
                    conclusion="success",
                    repository={"full_name": REPOSITORY},
                    html_url="https://github.com/example/run/42",
                )
            return self.fetch(path)

        checks = self.verify(fetch=pinned, ci_run_id=42)
        self.assertTrue(all(check["passed"] for check in checks.values()))
        self.assertIn("/actions/runs/42/attempts/2/jobs?per_page=100", seen)
        self.assertFalse(any(path.startswith("/actions/workflows/") for path in seen))

    def test_pinned_candidate_failure_or_wrong_identity_cannot_fall_back_to_other_ci(self):
        for field, value in (
            ("head_sha", "wrong"),
            ("conclusion", "failure"),
            ("status", "in_progress"),
            ("path", "other.yml"),
            ("event", "push"),
        ):

            def pinned(path):
                if path == "/actions/runs/42":
                    result = dict(
                        id=42,
                        run_attempt=1,
                        head_sha=self.commit,
                        event="workflow_dispatch",
                        path=".github/workflows/ci.yml",
                        status="completed",
                        conclusion="success",
                        repository={"full_name": REPOSITORY},
                    )
                    result[field] = value
                    return result
                return self.fetch(path)

            with self.subTest(field=field):
                checks = self.verify(fetch=pinned, ci_run_id=42)
                self.assertFalse(checks["hostedSourceCi"]["passed"])
                self.assertFalse(checks["hostedNativeCi"]["passed"])

    def test_tag_pointing_to_another_commit_fails(self):
        self.reference["sha"] = "c" * 40
        self.assertFalse(self.verify()["publishedSourceTag"]["passed"])

    def test_checksum_mismatch_is_not_approved_by_release_metadata(self):
        checks = self.verify(digest=lambda url, size: "d" * 64)
        self.assertFalse(checks["swiftReleaseAsset"]["passed"])

    def test_incomplete_native_jobs_do_not_pass(self):
        for job in self.jobs:
            if job["name"] == "android-runtime":
                job["conclusion"] = "skipped"
        checks = self.verify()
        self.assertTrue(checks["hostedSourceCi"]["passed"])
        self.assertFalse(checks["hostedNativeCi"]["passed"])

    def test_draft_duplicate_or_redirected_assets_fail(self):
        for release in [
            {**self.release, "draft": True},
            {**self.release, "assets": self.release["assets"] * 2},
            {
                **self.release,
                "assets": [
                    {
                        **self.release["assets"][0],
                        "browser_download_url": "https://example.com/asset.zip",
                    }
                ],
            },
        ]:
            self.release = release
            with self.subTest(release=release):
                self.assertFalse(self.verify()["swiftReleaseAsset"]["passed"])

    def test_network_or_missing_release_is_a_blocker(self):
        def missing(path):
            raise urllib.error.HTTPError(path, 404, "not found", {}, None)

        checks = self.verify(fetch=missing)
        self.assertTrue(all(check["passed"] is False for check in checks.values()))

    def test_interrupted_metadata_blocks_only_the_unverified_observations(self):
        for prefix, failed_checks in [
            ("/actions/workflows/", {"hostedSourceCi", "hostedNativeCi"}),
            ("/git/ref/", {"publishedSourceTag"}),
            ("/releases/tags/", {"swiftReleaseAsset"}),
        ]:

            def interrupted(path):
                if path.startswith(prefix):
                    raise http.client.IncompleteRead(b"partial metadata", 100)
                return self.fetch(path)

            with self.subTest(endpoint=prefix):
                checks = self.verify(fetch=interrupted)
                for name, observation in checks.items():
                    self.assertIs(observation["passed"], name not in failed_checks)
                    if name in failed_checks:
                        self.assertIn("IncompleteRead", observation["reason"])

    def test_interrupted_asset_is_not_qualified(self):
        def interrupted(url, size):
            raise http.client.IncompleteRead(b"partial asset", size)

        checks = self.verify(digest=interrupted)
        self.assertFalse(checks["swiftReleaseAsset"]["passed"])
        self.assertIn("IncompleteRead", checks["swiftReleaseAsset"]["reason"])
        self.assertTrue(checks["hostedSourceCi"]["passed"])
        self.assertTrue(checks["hostedNativeCi"]["passed"])
        self.assertTrue(checks["publishedSourceTag"]["passed"])

    def test_failed_metadata_response_resources_are_closed(self):
        bodies = []

        def unavailable(path):
            body = io.BytesIO(b"rate limited")
            bodies.append(body)
            raise urllib.error.HTTPError(path, 403, "rate limited", {}, body)

        checks = self.verify(fetch=unavailable)
        self.assertTrue(all(check["passed"] is False for check in checks.values()))
        self.assertTrue(bodies)
        self.assertTrue(all(body.closed for body in bodies))

    def test_main_push_can_qualify_but_source_only_push_cannot(self):
        def pushed(path):
            result = self.fetch(path)
            if path.startswith("/actions/workflows/"):
                result["workflow_runs"][0]["event"] = "push"
            return result

        self.assertTrue(self.verify(fetch=pushed)["hostedNativeCi"]["passed"])
        for job in self.jobs:
            if job["name"] in NATIVE_JOBS:
                job["conclusion"] = "skipped"
        self.assertFalse(self.verify(fetch=pushed)["hostedNativeCi"]["passed"])


if __name__ == "__main__":
    unittest.main()
