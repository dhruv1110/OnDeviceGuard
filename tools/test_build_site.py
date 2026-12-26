import json
import pathlib
import sys
import tempfile
import unittest

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
import build_site


class BuildSiteTests(unittest.TestCase):
    def test_build_and_validate_default_base_url(self):
        with tempfile.TemporaryDirectory() as tmp:
            out = pathlib.Path(tmp) / "site"
            build_site.build_site(output_dir=out)
            build_site.validate_site(output_dir=out)

            version = build_site.sdk_version()
            caps = build_site.load_capabilities()
            self.assertIn(version, (out / "index.html").read_text(encoding="utf-8"))
            self.assertIn(version, (out / "llms.txt").read_text(encoding="utf-8"))
            self.assertIn(version, (out / "agents.txt").read_text(encoding="utf-8"))
            built_caps = json.loads((out / "capabilities.json").read_text(encoding="utf-8"))
            self.assertEqual(len(built_caps["detectors"]), len(caps["detectors"]))
            self.assertEqual(len(built_caps["packs"]), len(caps["packs"]))
            for page in ("catalog/index.html", "llms-full.txt"):
                content = (out / page).read_text(encoding="utf-8")
                for pack in caps["packs"]:
                    expected = "GuardPacks." + pack["id"].replace("@", ".")
                    self.assertIn(expected, content)

    def test_first_check_precedes_source_only_examples(self):
        import html
        import re

        with tempfile.TemporaryDirectory() as tmp:
            out = pathlib.Path(tmp) / "site"
            build_site.build_site(output_dir=out)
            snippets = []
            for path, target in (
                ("index.html", "code-flutter-usage"),
                ("docs/index.html", "doc-flutter-low"),
            ):
                page = (out / path).read_text()
                start = page.index(f'id="{target}"')
                code = page[page.index(">", start) + 1 : page.index("</code>", start)]
                snippets.append(html.unescape(re.sub(r"<[^>]+>", "", code)))
                self.assertIn("import 'package:ondevice_guard/ondevice_guard.dart';", snippets[-1])
                self.assertIn("result.status != GuardStatus.complete", snippets[-1])
                self.assertIn("await guard.close()", snippets[-1])
                self.assertNotIn("GuardPacks", snippets[-1])
            self.assertEqual(*snippets)
            home = (out / "index.html").read_text()
            kotlin = home.split('id="code-kotlin-usage"', 1)[1].split("</code>", 1)[0]
            self.assertIn("captureUtf8", kotlin)
            self.assertIn("throwOnInvalidSequence", kotlin)
            self.assertNotIn("captureText", kotlin)
            self.assertLess(page.index('id="doc-flutter-low"'), page.index('id="doc-flutter-form"'))

    def test_native_examples_match_the_guide_and_readme(self):
        import html
        import re

        with tempfile.TemporaryDirectory() as tmp:
            out = pathlib.Path(tmp) / "site"
            build_site.build_site(output_dir=out)
            readme = (build_site.ROOT / "README.md").read_text()
            for language in ("swift", "kotlin", "rust"):
                for path, target in (
                    ("index.html", f"code-{language}-usage"),
                    ("docs/index.html", f"doc-{language}"),
                ):
                    page = (out / path).read_text()
                    code = page.split(f'id="{target}"', 1)[1].split("</code>", 1)[0]
                    raw = html.unescape(re.sub(r"<[^>]+>", "", code.split(">", 1)[1]))
                    self.assertIn(f"```{language}\n{raw}\n```", readme)

    def test_moved_guide_links_preserve_destinations(self):
        base = "https://example.invalid/subpath"
        text = "[setup](#flutter) [packs](PACKS.md#native-sessions) [app](../README.md#flutter)"
        links = build_site.rewrite_md_links(text, base, "docs/LOCAL_AI.md")
        self.assertIn(f"({base}/docs/local-ai.md#flutter)", links)
        self.assertIn(f"({base}/docs/packs.md#native-sessions)", links)
        self.assertIn(
            "(https://github.com/dhruv1110/OnDeviceGuard/blob/main/README.md#flutter)", links
        )

    def test_validator_rejects_invalid_anchors_and_copy_targets(self):
        with tempfile.TemporaryDirectory() as tmp:
            out = pathlib.Path(tmp) / "site"
            build_site.build_site(output_dir=out)
            index = out / "index.html"
            page = index.read_text()
            for element, error in (
                ('<a href="docs/#missing">Guide</a>', "Missing anchor"),
                ('<button data-copy-target="missing">Copy</button>', "Missing anchor"),
                ('<p id="quick-start">Extra</p>', "Duplicate element ID"),
            ):
                with self.subTest(element=element):
                    index.write_text(page.replace("</body>", element + "</body>"))
                    with self.assertRaisesRegex(ValueError, error):
                        build_site.validate_site(output_dir=out)

    def test_source_preview_is_distinct_from_beta(self):
        notice = build_site.source_notice("0.1.0-beta.3")
        self.assertIn("local LLM", notice)
        for prompt in build_site.build_prompts("https://example.invalid", "0.1.0-beta.3").values():
            self.assertIn(notice, prompt)
        self.assertEqual(build_site.source_notice("0.2.0-beta.1"), "")
        self.assertEqual(build_site.registry_version("0.1.0-beta.3"), "0.1.0-beta.2")
        self.assertEqual(build_site.registry_version("0.2.0-beta.1"), "0.2.0-beta.1")

    def test_custom_base_url_override(self):
        custom_url = "https://ondeviceguard.dev"
        with tempfile.TemporaryDirectory() as tmp:
            out = pathlib.Path(tmp) / "site"
            build_site.build_site(output_dir=out, base_url=custom_url)
            build_site.validate_site(output_dir=out, base_url=custom_url)

            self.assertIn(
                f'<link rel="canonical" href="{custom_url}/">',
                (out / "index.html").read_text(encoding="utf-8"),
            )
            self.assertIn(
                f"Sitemap: {custom_url}/sitemap.xml",
                (out / "robots.txt").read_text(encoding="utf-8"),
            )
            self.assertIn(
                f"{custom_url}/agents.txt",
                (out / "llms.txt").read_text(encoding="utf-8"),
            )

    def test_code_blocks_are_syntax_highlighted(self):
        with tempfile.TemporaryDirectory() as tmp:
            out = pathlib.Path(tmp) / "site"
            build_site.build_site(output_dir=out)
            for rel in ("index.html", "docs/index.html"):
                text = (out / rel).read_text(encoding="utf-8")
                self.assertIn('class="tok-keyword"', text, f"Missing keyword tokens in {rel}")
                self.assertIn('class="tok-string"', text, f"Missing string tokens in {rel}")
            prompts_html = (out / "prompts/index.html").read_text(encoding="utf-8")
            self.assertIn('class="tok-keyword"', prompts_html)
            self.assertIn('class="tok-type"', prompts_html)

    def test_validator_rejects_broken_internal_link(self):
        with tempfile.TemporaryDirectory() as tmp:
            out = pathlib.Path(tmp) / "site"
            build_site.build_site(output_dir=out)
            index = out / "index.html"
            index.write_text(
                index.read_text(encoding="utf-8").replace(
                    "</body>", '<a href="./does-not-exist/">Broken</a></body>'
                ),
                encoding="utf-8",
            )
            with self.assertRaisesRegex(ValueError, "Broken internal reference"):
                build_site.validate_site(output_dir=out)

    def test_validator_rejects_invalid_json_ld(self):
        with tempfile.TemporaryDirectory() as tmp:
            out = pathlib.Path(tmp) / "site"
            build_site.build_site(output_dir=out)
            index = out / "index.html"
            index.write_text(
                index.read_text(encoding="utf-8").replace(
                    "</head>",
                    '<script type="application/ld+json">{bad json</script></head>',
                ),
                encoding="utf-8",
            )
            with self.assertRaises(json.JSONDecodeError):
                build_site.validate_site(output_dir=out)


if __name__ == "__main__":
    unittest.main()
