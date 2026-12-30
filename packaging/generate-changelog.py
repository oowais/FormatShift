#!/usr/bin/env python3
"""Generate release notes from conventional commits.

Groups commits between two refs (default: previous tag..HEAD, or the full
history for the first tag) into markdown sections by commit type:

    feat(scope)!: description   -> Breaking changes / Features
    fix(scope): description     -> Bug fixes
    docs|ci|packaging|build     -> Documentation / CI & packaging
    everything else             -> Other changes

Usage:
    python3 packaging/generate-changelog.py [--from REV] [--to REV]
                                            [--title TITLE] [--output FILE]

Used by the release workflows to fill the GitHub Release body
(action-gh-release body_path) instead of the bare auto-generated notes.
Stdlib only; requires git history (checkout with fetch-depth: 0).
"""

import argparse
import os
import re
import subprocess
import sys

SECTION_ORDER = [
    ("breaking", "Breaking changes"),
    ("feat", "Features"),
    ("fix", "Bug fixes"),
    ("docs", "Documentation"),
    ("ci", "CI & packaging"),
    ("other", "Other changes"),
]

TYPE_MAP = {
    "feat": "feat",
    "fix": "fix",
    "docs": "docs",
    "ci": "ci",
    "packaging": "ci",
    "build": "ci",
    "test": "other",
    "refactor": "other",
    "perf": "other",
    "style": "other",
    "chore": "other",
}

COMMIT_RE = re.compile(r"^(?P<type>[a-z]+)(?:\((?P<scope>[^)]+)\))?(?P<breaking>!)?:\s+(?P<desc>.+)$")


def git(*args):
    # git log output is UTF-8 regardless of the Windows locale codepage.
    return subprocess.run(
        ["git", *args], check=True, capture_output=True, text=True, encoding="utf-8"
    ).stdout


def previous_tag(to_ref):
    """The newest tag strictly before to_ref, or None for the first release.

    Tags pointing at to_ref's own commit are skipped: on a tag push the
    workflow passes --to HEAD with HEAD == the tag commit, and the range
    must start at the *previous* tag, not the tag being released.
    Compares commit SHAs (peeling annotated tags), not ref names, so
    --to HEAD, --to <sha> and --to <tag> all behave identically.
    """
    to_sha = git("rev-parse", f"{to_ref}^{{commit}}").strip()
    tags = git("tag", "--sort=-version:refname", "--merged", to_ref).split()
    for tag in tags:
        if git("rev-parse", f"{tag}^{{commit}}").strip() != to_sha:
            return tag
    return None


def collect_commits(from_ref, to_ref):
    rev_range = f"{from_ref}..{to_ref}" if from_ref else to_ref
    out = git(
        "log", "--no-merges", "--format=%H%x00%s", rev_range
    )
    commits = []
    for line in out.splitlines():
        if not line.strip():
            continue
        sha, _, subject = line.partition("\x00")
        commits.append((sha[:7], subject))
    return commits


def classify(subject):
    m = COMMIT_RE.match(subject)
    if not m:
        return "other", None, subject
    ctype = m.group("type")
    scope = m.group("scope")
    desc = m.group("desc")
    if m.group("breaking"):
        return "breaking", scope, desc
    return TYPE_MAP.get(ctype, "other"), scope, desc


def render(title, commits):
    sections = {key: [] for key, _ in SECTION_ORDER}
    for sha, subject in commits:
        section, scope, desc = classify(subject)
        scope_prefix = f"**{scope}:** " if scope else ""
        sections[section].append(f"- {scope_prefix}{desc} (`{sha}`)")

    lines = []
    if title:
        lines += [f"## {title}", ""]
    lines.append("## What's changed")
    lines.append("")
    for key, label in SECTION_ORDER:
        items = sections[key]
        if not items:
            continue
        lines.append(f"### {label}")
        lines.append("")
        lines.extend(items)
        lines.append("")
    return "\n".join(lines).rstrip() + "\n"


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--from", dest="from_ref", default=None)
    parser.add_argument("--to", dest="to_ref", default="HEAD")
    parser.add_argument("--title", default=None)
    parser.add_argument("--prepend", default=None,
                        help="markdown file prepended to the notes (e.g. install instructions)")
    parser.add_argument("--output", default=None)
    args = parser.parse_args()

    from_ref = args.from_ref
    if from_ref is None:
        from_ref = previous_tag(args.to_ref)

    commits = collect_commits(from_ref, args.to_ref)
    if not commits:
        print("no commits in range", file=sys.stderr)
        sys.exit(1)

    notes = render(args.title, commits)
    if args.prepend:
        with open(args.prepend, encoding="utf-8") as f:
            notes = f.read().rstrip() + "\n\n---\n\n" + notes
    if args.output:
        out_dir = os.path.dirname(os.path.abspath(args.output))
        os.makedirs(out_dir, exist_ok=True)
        with open(args.output, "w", encoding="utf-8", newline="\n") as f:
            f.write(notes)
        print(f"wrote {args.output} ({len(commits)} commits)")
    else:
        sys.stdout.write(notes)


if __name__ == "__main__":
    main()
