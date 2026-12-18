"""Validate internal Markdown links and GitHub-style heading anchors.

Every tracked Markdown file is checked for relative links and anchors. External
URLs are ignored; relative targets must exist inside the checkout, and fragment
anchors must match a GitHub-style heading slug or an explicit HTML id/name in
the destination Markdown file. Fenced code blocks, inline code spans and HTML
comments are ignored so documentation examples do not become false failures.

Run ``python core/cli.py links`` to check the repository. ``nova verify`` also
runs the same check, and CI invokes both commands.
"""

from __future__ import annotations

import argparse
import bisect
import html
import posixpath
import re
import subprocess
from dataclasses import dataclass
from pathlib import Path
from urllib.parse import unquote

import project as p

MARKDOWN_SUFFIX = ".md"
FENCE_OPEN = re.compile(r"^ {0,3}(`{3,}|~{3,})(.*)$")
HEADING = re.compile(r"^ {0,3}(#{1,6})(?:[ \t]+(.*?))?[ \t]*$")
SETEXT_UNDERLINE = re.compile(r"^ {0,3}(?:=+|-+)[ \t]*$")
HTML_ANCHOR = re.compile(
    r"<[A-Za-z][^>]*?\b(?:id|name)\s*=\s*([\"'])([^\"']+)\1",
    re.IGNORECASE,
)
REFERENCE_DEFINITION = re.compile(
    r"^ {0,3}\[([^\]]+)\]:[ \t]*(.*)$", re.MULTILINE
)
SCHEME = re.compile(r"^([A-Za-z][A-Za-z0-9+.-]*):")


@dataclass(frozen=True)
class Link:
    """One Markdown link destination and its source line."""

    line: int
    destination: str


@dataclass(frozen=True)
class LinkIssue:
    """One broken internal link or anchor."""

    source: str
    line: int
    target: str
    message: str


def _is_escaped(text, index):
    backslashes = 0
    index -= 1
    while index >= 0 and text[index] == "\\":
        backslashes += 1
        index -= 1
    return backslashes % 2 == 1


def _mask_characters(fragment):
    """Replace non-newline characters with spaces, preserving offsets."""
    return "".join("\n" if character == "\n" else " " for character in fragment)


def _mask_fences_and_comments(text):
    """Blank fenced code blocks and HTML comments while keeping line numbers."""
    masked_lines = []
    fence_character = None
    fence_length = 0

    for line in text.splitlines(keepends=True):
        body = line.rstrip("\r\n")
        ending = line[len(body):]

        if fence_character is None:
            match = FENCE_OPEN.match(body)
            if match and not (
                match.group(1)[0] == "`" and "`" in match.group(2)
            ):
                fence_character = match.group(1)[0]
                fence_length = len(match.group(1))
                masked_lines.append(_mask_characters(body) + ending)
                continue
            masked_lines.append(line)
        else:
            close_pattern = re.compile(
                r"^ {0,3}"
                + re.escape(fence_character)
                + "{"
                + str(fence_length)
                + r",}[ \t]*$"
            )
            masked_lines.append(_mask_characters(body) + ending)
            if close_pattern.match(body):
                fence_character = None
                fence_length = 0

    masked = "".join(masked_lines)
    return re.sub(
        r"<!--.*?-->",
        lambda match: _mask_characters(match.group(0)),
        masked,
        flags=re.DOTALL,
    )


def _mask_inline_code(text):
    """Blank Markdown inline code spans while keeping offsets and newlines."""
    characters = list(text)
    length = len(text)
    index = 0

    while index < length:
        if text[index] != "`" or _is_escaped(text, index):
            index += 1
            continue

        run_end = index
        while run_end < length and text[run_end] == "`":
            run_end += 1
        run_length = run_end - index
        search = run_end
        closing = None

        while search < length:
            if text[search] != "`" or _is_escaped(text, search):
                search += 1
                continue
            candidate_end = search
            while candidate_end < length and text[candidate_end] == "`":
                candidate_end += 1
            if candidate_end - search == run_length:
                closing = candidate_end
                break
            search = candidate_end

        if closing is None:
            index = run_end
            continue

        for position in range(index, closing):
            if characters[position] != "\n":
                characters[position] = " "
        index = closing

    return "".join(characters)


def rendered_markdown(text):
    """Return text with non-rendered regions masked out."""
    return _mask_inline_code(_mask_fences_and_comments(text))


def _matching_open_bracket(text, close_index):
    depth = 0
    index = close_index - 1

    while index >= 0:
        character = text[index]
        if _is_escaped(text, index):
            index -= 1
            continue
        if character == "]":
            depth += 1
        elif character == "[":
            if depth == 0:
                return index
            depth -= 1
        index -= 1

    return None


def _destination_start(text, open_paren):
    index = open_paren + 1
    while index < len(text) and text[index] in " \t":
        index += 1

    if index < len(text) and text[index] == "<":
        close = text.find(">", index + 1)
        if close == -1 or "\n" in text[index + 1:close]:
            return None
        destination = text[index + 1:close]
        index = close + 1
    else:
        parts = []
        depth = 0
        while index < len(text):
            character = text[index]
            if character == "\\" and index + 1 < len(text):
                next_character = text[index + 1]
                if next_character in "()<>":
                    parts.append(next_character)
                    index += 2
                    continue
            if character in " \t\r\n":
                break
            if character == "(":
                depth += 1
                parts.append(character)
                index += 1
                continue
            if character == ")":
                if depth == 0:
                    break
                depth -= 1
                parts.append(character)
                index += 1
                continue
            parts.append(character)
            index += 1
        destination = "".join(parts)

    while index < len(text) and text[index] in " \t\r\n":
        index += 1

    if index < len(text) and text[index] == ")":
        return destination

    if index < len(text) and text[index] in "\"'(":
        quote = ")" if text[index] == "(" else text[index]
        index += 1
        while index < len(text):
            if text[index] == "\\":
                index += 2
                continue
            if text[index] == quote:
                index += 1
                break
            index += 1
        while index < len(text) and text[index] in " \t\r\n":
            index += 1
        if index < len(text) and text[index] == ")":
            return destination

    return None


def _line_collector(text):
    starts = [0]
    for index, character in enumerate(text):
        if character == "\n":
            starts.append(index + 1)
    return lambda offset: bisect.bisect_right(starts, offset)


def extract_links(text):
    """Return inline links/images and reference definitions outside code."""
    rendered = rendered_markdown(text)
    line_number = _line_collector(rendered)
    links = []
    index = 0
    length = len(rendered)

    while index < length - 1:
        if (
            rendered[index] == "]"
            and rendered[index + 1] == "("
            and not _is_escaped(rendered, index)
        ):
            open_bracket = _matching_open_bracket(rendered, index)
            if open_bracket is not None:
                destination = _destination_start(rendered, index + 1)
                if destination is not None:
                    links.append(Link(line_number(open_bracket), destination))
        index += 1

    for match in REFERENCE_DEFINITION.finditer(rendered):
        remainder = match.group(2).strip()
        if not remainder:
            continue
        if remainder.startswith("<"):
            close = remainder.find(">")
            if close == -1:
                continue
            destination = remainder[1:close]
        else:
            destination = remainder.split()[0]
        links.append(Link(line_number(match.start()), destination))

    links.sort(key=lambda item: (item.line, item.destination))
    return links


def _plain_heading(text):
    """Approximate the rendered text of a heading for slug generation."""
    value = re.sub(r"<[^>]+>", "", text)
    value = re.sub(r"!\[([^\]]*)\]\([^)]*\)", r"\1", value)
    value = re.sub(r"\[([^\]]*)\]\([^)]*\)", r"\1", value)
    value = re.sub(r"\[([^\]]*)\]\[[^\]]*\]", r"\1", value)
    value = html.unescape(value)
    value = value.replace("`", "").replace("*", "").replace("~", "")
    value = re.sub(r"(?<!\w)_{1,2}|_{1,2}(?!\w)", "", value)
    return value.strip()


def heading_slug(text):
    """Return the GitHub-style base anchor slug for heading text."""
    value = _plain_heading(text).lower()
    value = re.sub(r"[^\w\- ]", "", value, flags=re.UNICODE)
    return value.replace(" ", "-")


def _front_matter_end(lines):
    if not lines or lines[0].strip() != "---":
        return 0
    for index in range(1, len(lines)):
        if lines[index].strip() in ("---", "..."):
            return index + 1
    return 0


def collect_anchors(text):
    """Return all anchors that a browser can target in one Markdown file."""
    masked = _mask_fences_and_comments(text)
    lines = masked.splitlines()
    anchors = set()
    generated_seen = set()
    occurrences = {}

    def add_heading(raw):
        base = heading_slug(raw)
        if not base:
            return
        slug = base
        if slug in generated_seen:
            count = occurrences.get(base, 1)
            while base + "-" + str(count) in generated_seen:
                count += 1
            slug = base + "-" + str(count)
            occurrences[base] = count + 1
        else:
            occurrences[base] = 1
        generated_seen.add(slug)
        anchors.add(slug)

    index = _front_matter_end(lines)
    while index < len(lines):
        line = lines[index]
        match = HEADING.match(line)
        if match:
            raw = match.group(2) or ""
            raw = re.sub(r"[ \t]+#+[ \t]*$", "", raw).strip()
            if raw:
                add_heading(raw)
            index += 1
            continue

        if (
            line.strip()
            and index + 1 < len(lines)
            and SETEXT_UNDERLINE.match(lines[index + 1])
            and not re.match(r"^ {0,3}(?:[-*+>]|\d+[.)])(?:[ \t]|$)", line)
        ):
            add_heading(line.strip())
            index += 2
            continue
        index += 1

    for match in HTML_ANCHOR.finditer(masked):
        anchors.add(html.unescape(match.group(2)))

    return anchors


def markdown_files(root):
    """Return all Markdown files below root as sorted POSIX relative paths."""
    root = Path(root)
    found = []
    for path in root.rglob("*"):
        if path.is_file() and path.suffix.lower() == MARKDOWN_SUFFIX:
            found.append(path.relative_to(root).as_posix())
    return sorted(found)


def tracked_markdown_files(root=None):
    """Return tracked Markdown files, walking only outside a Git checkout.

    A Git checkout must provide its tracked-file list. If Git metadata is
    present but ``git ls-files`` cannot run (for example missing Git, a broken
    repository, or a dubious-ownership rejection), fail instead of silently
    validating untracked files from a filesystem walk.
    """
    root = p.ROOT if root is None else Path(root)
    git_checkout = (root / ".git").exists()
    tracked = None

    if git_checkout:
        if root.resolve() == p.ROOT.resolve():
            try:
                tracked = p.tracked_files()
            except (OSError, p.ToolError) as error:
                raise p.ToolError(
                    "Cannot list tracked Markdown files in the Git checkout: "
                    + str(error)
                    + ". Check Git and the repository safe.directory setting."
                ) from error
        else:
            try:
                completed = subprocess.run(
                    ["git", "ls-files", "-z"],
                    cwd=str(root),
                    stdout=subprocess.PIPE,
                    stderr=subprocess.PIPE,
                    check=False,
                )
            except OSError as error:
                raise p.ToolError(
                    "Cannot run git ls-files in the Git checkout: " + str(error)
                ) from error
            if completed.returncode != 0:
                detail = completed.stderr.decode("utf-8", "replace").strip()
                message = "git ls-files failed with exit code " + str(
                    completed.returncode
                )
                if detail:
                    message += ": " + detail
                raise p.ToolError(
                    "Cannot list tracked Markdown files in the Git checkout: "
                    + message
                )
            tracked = sorted(
                item
                for item in completed.stdout.decode("utf-8", "replace").split("\0")
                if item
            )

    if tracked is None:
        return markdown_files(root)

    return sorted(
        path
        for path in tracked
        if path.lower().endswith(MARKDOWN_SUFFIX)
        and (root / Path(*path.split("/"))).is_file()
    )


def _is_external(destination):
    if destination.startswith("//"):
        return True
    match = SCHEME.match(destination)
    return bool(match) and len(match.group(1)) > 1


def _split_target(destination):
    raw_path, _separator, fragment = destination.partition("#")
    raw_path = raw_path.split("?", 1)[0]
    return raw_path, fragment


def _resolve_target(source, raw_path):
    """Return a normalized repository-relative path, or None if invalid."""
    path = unquote(raw_path)
    if not path:
        return ""
    if re.match(r"^[A-Za-z]:[\\/]", path) or path.startswith("\\\\"):
        return None
    path = path.replace("\\", "/")
    if path.startswith("/"):
        resolved = posixpath.normpath(path.lstrip("/"))
    else:
        resolved = posixpath.normpath(
            posixpath.join(posixpath.dirname(source), path)
        )
    if resolved == ".":
        return ""
    if resolved == ".." or resolved.startswith("../"):
        return None
    return resolved


def _disk_path(root, relative):
    if not relative:
        return root
    return root / Path(*relative.split("/"))


def format_issue(issue):
    """Format one link issue for command and verifier output."""
    return "{}:{}: {} (target '{}')".format(
        issue.source, issue.line, issue.message, issue.target
    )


def validate_files(root, files):
    """Validate every Markdown file in ``files`` under ``root``."""
    root = Path(root)
    issues = []
    anchor_cache = {}
    target_cache = {}

    for source in sorted(files):
        source_path = _disk_path(root, source)
        try:
            text = source_path.read_text(encoding="utf-8", errors="replace")
        except OSError as error:
            issues.append(
                LinkIssue(
                    source=source,
                    line=1,
                    target=source,
                    message="cannot read Markdown file: " + str(error),
                )
            )
            continue

        for link in extract_links(text):
            destination = link.destination.strip()
            if not destination or _is_external(destination):
                continue

            raw_path, fragment = _split_target(destination)
            simple_path = unquote(raw_path.replace("\\", "/"))
            if re.match(r"^[A-Za-z]:[\\/]", simple_path) or simple_path.startswith(
                ("//", "\\\\")
            ):
                issues.append(
                    LinkIssue(
                        source=source,
                        line=link.line,
                        target=destination,
                        message="absolute paths are not portable repository links",
                    )
                )
                continue

            resolved = _resolve_target(source, raw_path)
            if resolved is None:
                issues.append(
                    LinkIssue(
                        source=source,
                        line=link.line,
                        target=destination,
                        message="link target escapes the repository root",
                    )
                )
                continue

            target_relative = resolved if resolved else source
            target_path = _disk_path(root, target_relative)
            if target_relative not in target_cache:
                target_cache[target_relative] = target_path.exists()
            if not target_cache[target_relative]:
                issues.append(
                    LinkIssue(
                        source=source,
                        line=link.line,
                        target=destination,
                        message="relative link target does not exist",
                    )
                )
                continue

            if not fragment:
                continue

            anchor = unquote(fragment)
            if not anchor:
                continue

            if not target_path.is_file() or target_path.suffix.lower() != MARKDOWN_SUFFIX:
                if target_path.is_dir():
                    issues.append(
                        LinkIssue(
                            source=source,
                            line=link.line,
                            target=destination,
                            message="fragment anchor targets a directory",
                        )
                    )
                continue

            if target_relative not in anchor_cache:
                try:
                    target_text = target_path.read_text(
                        encoding="utf-8", errors="replace"
                    )
                except OSError:
                    target_text = ""
                anchor_cache[target_relative] = collect_anchors(target_text)

            if anchor not in anchor_cache[target_relative]:
                issues.append(
                    LinkIssue(
                        source=source,
                        line=link.line,
                        target=destination,
                        message="heading anchor not found in "
                        + target_relative,
                    )
                )

    issues.sort(
        key=lambda issue: (issue.source, issue.line, issue.target, issue.message)
    )
    return issues


def check_tree(root):
    """Check all Markdown files below a directory, including untracked ones."""
    root = Path(root)
    files = markdown_files(root)
    return len(files), validate_files(root, files)


def check_repository(root=None):
    """Return the tracked Markdown count and all internal link problems."""
    root = p.ROOT if root is None else Path(root)
    try:
        files = tracked_markdown_files(root)
    except p.ToolError as error:
        return 0, [
            LinkIssue(
                source=".git",
                line=1,
                target="git ls-files",
                message="cannot determine tracked Markdown files: " + str(error),
            )
        ]
    return len(files), validate_files(root, files)


def main(argv=None):
    parser = argparse.ArgumentParser(
        prog="nova links",
        description=(
            "Validate relative links and heading anchors in tracked Markdown "
            "documentation."
        ),
    )
    parser.parse_args(argv)

    p.info("NOVA OS documentation links")
    p.info("Host: " + p.host_description())

    count, issues = check_repository()
    if issues:
        p.failed("Internal Markdown links or anchors are broken:")
        for issue in issues:
            p.failed(" - " + format_issue(issue))
        return 1

    p.ok(
        "Internal Markdown links and anchors are valid ("
        + str(count)
        + " Markdown files)."
    )
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
