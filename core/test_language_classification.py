"""Static checks for GitHub Linguist classification in .gitattributes.

These tests parse the tracked attribute rules locally. They do not call the
GitHub API or require the Linguist gem. Multi-word Linguist names are written
with hyphens in attribute values because Git attributes are whitespace
delimited; the canonical names are documented in .gitattributes.
"""

from __future__ import annotations

import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
ATTRIBUTES_PATH = ROOT / ".gitattributes"

ALLOWED_ATTRIBUTE_TOKENS = {
    "text",
    "text=auto",
    "binary",
    "eol=lf",
    "eol=crlf",
    "linguist-detectable=true",
    "linguist-detectable=false",
    "linguist-generated",
}

# Linguist language names used by this repository. Multi-word names use the
# hyphenated linguist-language override form documented by GitHub Linguist.
ALLOWED_LANGUAGE_OVERRIDES = {
    "C",
    "C#",
    "C++",
    "ASL",
    "Assembly",
    "Batchfile",
    "CODEOWNERS",
    "Git-Attributes",
    "GLSL",
    "Go",
    "Glyph-Bitmap-Distribution-Format",
    "HLSL",
    "INI",
    "Ignore-List",
    "JSON",
    "JSON-with-Comments",
    "Java",
    "JavaScript",
    "Kotlin",
    "Linker-Script",
    "Lua",
    "Makefile",
    "Markdown",
    "PowerShell",
    "Python",
    "Rust",
    "SVG",
    "Shell",
    "TOML",
    "Text",
    "TypeScript",
    "WebAssembly",
    "WGSL",
    "YAML",
    "reStructuredText",
}


def attribute_text():
    return ATTRIBUTES_PATH.read_text(encoding="utf-8")


def attribute_rules():
    """Return a list of (pattern, tokens) for non-comment rule lines."""
    rules = []
    for raw_line in attribute_text().splitlines():
        line = raw_line.strip()
        if not line or line.startswith("#"):
            continue
        parts = line.split()
        rules.append((parts[0], parts[1:]))
    return rules


def rule_tokens(pattern):
    """Return the combined attribute tokens for an exact pattern."""
    tokens = set()
    for rule_pattern, rule_attrs in attribute_rules():
        if rule_pattern == pattern:
            tokens.update(rule_attrs)
    return tokens


def language_for(pattern):
    for token in rule_tokens(pattern):
        if token.startswith("linguist-language="):
            return token.split("=", 1)[1]
    return None


class LanguageClassificationTests(unittest.TestCase):
    def test_rules_parse_with_only_known_attribute_tokens(self):
        rules = attribute_rules()
        self.assertTrue(rules, ".gitattributes has no rules")

        for pattern, tokens in rules:
            self.assertTrue(pattern, "rule has an empty pattern")
            self.assertTrue(tokens, "rule has no attributes: " + pattern)
            for token in tokens:
                if token.startswith("linguist-language="):
                    language = token.split("=", 1)[1]
                    self.assertIn(
                        language,
                        ALLOWED_LANGUAGE_OVERRIDES,
                        "unexpected linguist-language value in rule for "
                        + pattern
                        + ": "
                        + token,
                    )
                else:
                    self.assertIn(
                        token,
                        ALLOWED_ATTRIBUTE_TOKENS,
                        "unexpected attribute token in rule for "
                        + pattern
                        + ": "
                        + token,
                    )

    def test_multiword_canonical_names_use_linguist_hyphen_form(self):
        text = attribute_text()
        pairs = {
            "Linker Script": "Linker-Script",
            "Git Attributes": "Git-Attributes",
            "Ignore List": "Ignore-List",
            "JSON with Comments": "JSON-with-Comments",
            "Glyph Bitmap Distribution Format": "Glyph-Bitmap-Distribution-Format",
        }
        for canonical, token in pairs.items():
            with self.subTest(canonical=canonical):
                self.assertIn(canonical, text)
                self.assertIn("linguist-language=" + token, text)
                self.assertNotIn("linguist-language=" + canonical, text)

        self.assertEqual(language_for("*.ld"), "Linker-Script")
        self.assertEqual(language_for("*.lds"), "Linker-Script")
        self.assertEqual(language_for(".gitattributes"), "Git-Attributes")
        self.assertEqual(language_for(".gitignore"), "Ignore-List")
        self.assertEqual(language_for("*.jsonc"), "JSON-with-Comments")

    def test_stale_rule_and_generated_language_page_comment_are_absent(self):
        patterns = {pattern for pattern, _tokens in attribute_rules()}
        self.assertNotIn("scripts/nova", patterns)
        self.assertNotIn("scripts/nova", attribute_text())
        self.assertNotIn("generated language page", attribute_text().lower())

    def test_third_party_and_boot_exclusions_remain(self):
        exclusions = [
            "tools/limine/limine.c",
            "tools/limine/Makefile",
            "tools/limine/limine-bios-hdd.h",
            "boot/limine/limine.conf",
        ]
        for pattern in exclusions:
            with self.subTest(pattern=pattern):
                self.assertIn("linguist-detectable=false", rule_tokens(pattern))

        self.assertIn("linguist-generated", rule_tokens("tools/limine/limine-bios-hdd.h"))

    def test_genuine_language_rules_are_present(self):
        expected = {
            "*.rs": "Rust",
            "*.s": "Assembly",
            "*.S": "Assembly",
            "*.asm": "Assembly",
            "*.nasm": "Assembly",
            "*.c": "C",
            "*.h": "C",
            "*.cc": "C++",
            "*.cpp": "C++",
            "*.cxx": "C++",
            "*.hh": "C++",
            "*.hpp": "C++",
            "*.hxx": "C++",
            "*.ps1": "PowerShell",
            "*.psm1": "PowerShell",
            "*.psd1": "PowerShell",
            "*.bat": "Batchfile",
            "*.cmd": "Batchfile",
            "*.sh": "Shell",
            "*.bash": "Shell",
            "*.zsh": "Shell",
            "Makefile": "Makefile",
            "makefile": "Makefile",
            "GNUmakefile": "Makefile",
            "*.mk": "Makefile",
            "*.mak": "Makefile",
            "*.ld": "Linker-Script",
            "*.lds": "Linker-Script",
            "*.asl": "ASL",
            "*.dsl": "ASL",
            "*.glsl": "GLSL",
            "*.vert": "GLSL",
            "*.frag": "GLSL",
            "*.comp": "GLSL",
            "*.geom": "GLSL",
            "*.hlsl": "HLSL",
            "*.hlsli": "HLSL",
            "*.wgsl": "WGSL",
            "*.cs": "C#",
            "*.lua": "Lua",
            "*.wat": "WebAssembly",
            "*.wast": "WebAssembly",
            "*.py": "Python",
            "*.js": "JavaScript",
            "*.mjs": "JavaScript",
            "*.cjs": "JavaScript",
            "*.ts": "TypeScript",
            "*.tsx": "TypeScript",
            "*.java": "Java",
            "*.kt": "Kotlin",
            "*.kts": "Kotlin",
            "*.go": "Go",
            "*.toml": "TOML",
            "Cargo.lock": "TOML",
            "*.json": "JSON",
            "*.jsonc": "JSON-with-Comments",
            "*.yml": "YAML",
            "*.yaml": "YAML",
            "*.cff": "YAML",
            "*.cfg": "INI",
            "*.conf": "INI",
            "*.ini": "INI",
            "*.md": "Markdown",
            "*.txt": "Text",
            "*.rst": "reStructuredText",
            "*.svg": "SVG",
            "*.bdf": "Glyph-Bitmap-Distribution-Format",
        }
        for pattern, language in expected.items():
            with self.subTest(pattern=pattern):
                self.assertEqual(language_for(pattern), language)

    def test_genuine_source_rules_are_not_hidden_from_statistics(self):
        source_patterns = [
            "*.rs",
            "*.s",
            "*.S",
            "*.asm",
            "*.nasm",
            "*.c",
            "*.cc",
            "*.cpp",
            "*.cxx",
            "*.hh",
            "*.hpp",
            "*.hxx",
            "*.ps1",
            "*.psm1",
            "*.psd1",
            "*.bat",
            "*.cmd",
            "*.sh",
            "*.bash",
            "*.zsh",
            "*.py",
            "*.js",
            "*.mjs",
            "*.cjs",
            "*.ts",
            "*.tsx",
            "*.java",
            "*.kt",
            "*.kts",
            "*.go",
            "*.cs",
            "*.lua",
            "*.wat",
            "*.wast",
            "*.glsl",
            "*.vert",
            "*.frag",
            "*.comp",
            "*.geom",
            "*.hlsl",
            "*.hlsli",
            "*.wgsl",
            "*.asl",
            "*.dsl",
            "*.ld",
            "*.lds",
        ]
        for pattern in source_patterns:
            with self.subTest(pattern=pattern):
                self.assertNotIn("linguist-detectable=false", rule_tokens(pattern))

    def test_non_code_data_and_prose_are_explicitly_excluded(self):
        expected_exclusions = [
            ".markdownlint-cli2.jsonc",
            ".github/CODEOWNERS",
            "*.bdf",
            "AUTHORS",
            "NOTICE",
            "*.svg",
            "*.md",
            "*.txt",
            "*.rst",
            "*.toml",
            "*.json",
            "*.jsonc",
            "*.yml",
            "*.yaml",
            ".gitattributes",
            ".gitignore",
            "boot/limine/limine.conf",
        ]
        for pattern in expected_exclusions:
            with self.subTest(pattern=pattern):
                if pattern == ".markdownlint-cli2.jsonc":
                    tokens = rule_tokens("*.jsonc")
                else:
                    tokens = rule_tokens(pattern)
                self.assertIn("linguist-detectable=false", tokens)

    def test_powershell_uses_lf_to_match_index_normalization(self):
        for pattern in ("*.ps1", "*.psm1", "*.psd1"):
            with self.subTest(pattern=pattern):
                tokens = rule_tokens(pattern)
                self.assertIn("eol=lf", tokens)
                self.assertNotIn("eol=crlf", tokens)

    def test_actual_source_extensions_are_classified(self):
        skipped = {".git", "target", "build", "__pycache__", ".freebuff"}
        actual = {}
        for path in ROOT.rglob("*"):
            if not path.is_file():
                continue
            relative = path.relative_to(ROOT).as_posix()
            if any(part in skipped for part in path.relative_to(ROOT).parts):
                continue
            if relative.startswith("tools/limine/"):
                continue
            if path.suffix in (".rs", ".py", ".ps1", ".sh", ".ld"):
                actual.setdefault(path.suffix, []).append(relative)
        self.assertEqual(
            set(actual),
            {".rs", ".py", ".ps1", ".sh", ".ld"},
            "unexpected or missing actual source extensions: " + repr(sorted(actual)),
        )
        expected_languages = {
            ".rs": "Rust",
            ".py": "Python",
            ".ps1": "PowerShell",
            ".sh": "Shell",
            ".ld": "Linker-Script",
        }
        for suffix, language in expected_languages.items():
            with self.subTest(suffix=suffix):
                self.assertEqual(language_for("*" + suffix), language)
                self.assertNotIn("linguist-detectable=false", rule_tokens("*" + suffix))
        for suffix in (".s", ".S", ".asm", ".nasm", ".c", ".cc", ".cpp", ".cxx", ".glsl", ".hlsl", ".wgsl"):
            with self.subTest(absent=suffix):
                self.assertNotIn(suffix, actual)


if __name__ == "__main__":
    unittest.main()
