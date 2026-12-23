#!/usr/bin/env python3
"""progress.py [-a]  How much of the engine's C has been replaced by Rust.

Reads the committed state of the engine repository, so it can run at any time and changes nothing. -a lists every file
instead of the largest ones.

What is counted: lines of the engine's .c files without blank lines and comments. A line is replaced when the build with
XRS_RUST leaves it out in favour of Rust: it is in the C half of an #if, or behind the `return` of a function that has
already called the Rust. C that still runs with some setting (debug cvars) counts as not replaced. The C glue that calls the Rust is not counted on either side. Headers are not
counted, and a line says nothing about how hard it is to port or how much time it takes in the game.
"""
import io
import re
import subprocess
import sys
import tarfile
from pathlib import Path

ENGINE = Path(__file__).resolve().parent.parent / "engine"


def git(*args):
    return subprocess.run(["git", "-C", str(ENGINE), *args], check=True, capture_output=True).stdout


def ends_function(block):
    """whether an #ifdef XRS_RUST block always returns, so that the C behind it is never reached"""
    text = re.sub(r"\"(\\.|[^\"\\])*\"|'(\\.|[^'\\])*'", "0", " ".join(block))
    statement, parens = "", 0
    scopes = []  # the { around the statement: True for a bare one, False if it belongs to an `if` or a loop
    for c in text:
        parens += (c == "(") - (c == ")")
        if c not in ";{}" or parens:
            statement += c
            continue
        if c == ";" and all(scopes) and re.match(r"\s*return\b", statement):
            return True
        if c == "{":
            scopes.append(not statement.strip())
        elif c == "}" and scopes:
            scopes.pop()
        statement = ""
    return False


def count(source):
    """(replaced, all) lines of one C file"""
    source = re.sub(r"/\*.*?\*/", lambda m: "\n" * m[0].count("\n"), source, flags=re.S)
    replaced = total = 0
    blocks = []  # of the #if around a line: "c" only without Rust, "rust" only with it, "off" never, "" anything else
    rust = []  # the lines of the current Rust block
    unreachable = False
    for raw in source.split("\n"):
        raw = re.sub(r"//.*", "", raw).rstrip()
        line = raw.strip()
        directive = re.match(r"#\s*(ifdef|ifndef|if|else|endif)\b\s*(.*)", line)
        if directive:
            word, condition = directive.groups()
            if word in ("else", "endif") and blocks:
                if blocks[-1] == "rust" and ends_function(rust):
                    unreachable = True
                ended = blocks.pop()
                if word == "else":
                    blocks.append({"c": "rust", "rust": "c", "off": ""}.get(ended, ended))
            elif word.startswith("if"):
                known = {("ifndef", "XRS_RUST"): "c", ("ifdef", "XRS_RUST"): "rust", ("if", "0"): "off"}
                blocks.append(known.get((word, condition), ""))
            rust = []
        elif line and "off" not in blocks:
            if "rust" in blocks:
                rust.append(raw)
                continue
            total += 1
            replaced += unreachable or "c" in blocks
            if raw == "}":
                unreachable = False
    return replaced, total


def measure(ref):
    """{file: (replaced, all)} of a commit"""
    with tarfile.open(fileobj=io.BytesIO(git("archive", ref, "--", ":(glob)*.c"))) as tar:
        return {m.name: count(tar.extractfile(m).read().decode("latin-1")) for m in tar if m.isfile()}


def total(files):
    return sum(r for r, _ in files.values()), sum(n for _, n in files.values())


def show(label, files):
    replaced, lines = total(files)
    share = replaced / lines
    print(f"{label:24} [{'#' * round(share * 40):40}] {share:6.1%}   {replaced} of {lines} lines")


def main():
    branches = git("for-each-ref", "--format=%(refname:short)", "refs/heads").decode().split()
    files = measure("main")
    show("Finished (main)", files)
    if "integrate" in branches and git("rev-list", "main..integrate"):
        files = measure("integrate")
        show("Merged, being checked", files)

    base = "integrate" if "integrate" in branches else "main"
    working = []
    for branch in branches:
        if branch.startswith("port-") and git("rev-list", f"{base}..{branch}"):
            start = git("merge-base", base, branch).decode().strip()
            working.append((total(measure(branch))[0] - total(measure(start))[0], branch[5:]))
    if working:
        print("\nOn their own branches, not merged yet (lines replaced in what is committed so far):")
        for lines, name in sorted(working, reverse=True):
            print(f"  {name:14} {lines:6}")

    print("\nBy file, replaced lines first:")
    ranked = sorted(files.items(), key=lambda f: (-f[1][0], -f[1][1]))
    shown = ranked if "-a" in sys.argv[1:] else [f for f in ranked if f[1][0]][:20]
    for name, (replaced, lines) in shown:
        print(f"  {name:28} {replaced:5} of {lines:5}  {replaced / max(lines, 1):4.0%}")


main()
