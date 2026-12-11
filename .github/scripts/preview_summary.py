"""The preview build's report: CI's preview job writes it to the run's summary and, on the repository's own pull
requests, to one comment on the pull request that each push updates.

    python3 -I preview_summary.py report <data dir> [<images URL>]   the Markdown, on stdout
    python3 -I preview_summary.py prune <current folder> <open PR numbers, comma-separated> -- <folder>...
                                                                     the ci-previews folders to remove, one a line

The report reads the event ($GITHUB_EVENT_PATH and the other GITHUB_* variables), the needs' results ($NEEDS, as
toJSON(needs)), $PUBLISH (why the PNGs were not published: "fork", "read-only" or "failed"), and from the data dir
what the job fetched with gh: artifacts.json (this run's artifacts), jobs.jsonl, commits.jsonl and files.jsonl (one
object a line), pr.json (the pull request as it is now, for its current title and description) and shots/ (the
account panel PNGs, when that artifact exists). The images URL is where the PNGs
were published, if they were.
Standard library only; the tests are in test_preview_summary.py.
"""

import json
import os
import re
import sys
from pathlib import Path

MARKER = "<!-- preview-build -->"
APP = "Actuaria-Studio-Essentials-"
SYSTEMS = ("macOS", "Linux", "Windows")
MAX_COMMITS = 30
MAX_FILES_PER_AREA = 25
MAX_DESCRIPTION_CHARS = 4000
MAX_DESCRIPTION_LINES = 80
# A comment holds 65536 characters.
MAX_REPORT_CHARS = 60000

# First match wins. Top-level Markdown files count as docs.
AREAS = (
    ("Desktop app", "`desktop/`", ("desktop/",)),
    ("Viewer", "`viewer/`", ("viewer/",)),
    ("hbench", "`src/`, `tests/`, Cargo", ("src/", "crates/", "tests/", "build.rs", "Cargo.toml", "Cargo.lock")),
    ("CI", "`.github/`", (".github/",)),
    ("Docs", "`docs/`, `*.md`", ("docs/",)),
)
OTHER = ("Other", "")

NOTES = {
    "macOS": "Apple silicon. Run the app from the opened .dmg rather than copying it over an installed app. macOS "
    "blocks it at first: run `xattr -d com.apple.quarantine <file>.dmg` before opening, or allow it in System "
    "Settings → Privacy & Security.",
    "Linux": "Installing it replaces an installed Actuaria Studio Essentials; reinstall a release to go back.",
    "Windows": "Installing it replaces an installed Actuaria Studio Essentials; reinstall a release to go back.",
}


def area(path):
    for name, label, prefixes in AREAS:
        if any(path == p or path.startswith(p) for p in prefixes):
            return name, label
    if "/" not in path and path.lower().endswith(".md"):
        return AREAS[4][0], AREAS[4][1]
    return OTHER


def group_files(files):
    """[(area, label, files, additions, deletions)] in AREAS order, areas with no file left out."""
    groups = {}
    for f in files:
        groups.setdefault(area(f["filename"]), []).append(f)
    order = [(n, l) for n, l, _ in AREAS] + [OTHER]
    return [
        (
            n,
            l,
            groups[(n, l)],
            sum(f.get("additions", 0) for f in groups[(n, l)]),
            sum(f.get("deletions", 0) for f in groups[(n, l)]),
        )
        for n, l in order
        if (n, l) in groups
    ]


def trim(text, max_chars, max_lines):
    """The text cut at a line end to fit both limits, and whether it was cut."""
    lines = text.splitlines()
    kept, size = [], 0
    for line in lines[:max_lines]:
        if size + len(line) + 1 > max_chars:
            break
        kept.append(line)
        size += len(line) + 1
    if len(kept) == len(lines):
        return text, False
    if not kept:
        # One very long first line.
        kept = [lines[0][: max_chars - 1] + "…"]
    if sum(1 for line in kept if line.lstrip().startswith(("```", "~~~"))) % 2:
        kept.append("```")
    return "\n".join(kept), True


def quiet(text):
    """@mentions that notify nobody: the bot's comment repeats text people already saw."""
    return re.sub(r"(?<![\w`/])@(?=[A-Za-z0-9])", "@\u200b", text)


def quote(text):
    return "\n".join(f"> {line}".rstrip() for line in text.splitlines())


def size(n):
    return f"{n / 1e6:.1f} MB" if n >= 1e6 else f"{n / 1e3:.0f} kB"


def context(env, event):
    """What the report says about the event: a pull request, a push or a dispatched run."""
    repo, server = env.get("GITHUB_REPOSITORY", ""), env.get("GITHUB_SERVER_URL", "https://github.com")
    run_id = env.get("GITHUB_RUN_ID", "")
    ctx = {
        "event": env.get("GITHUB_EVENT_NAME", ""),
        "repo": repo,
        "server": server,
        "run_id": run_id,
        "run_url": f"{server}/{repo}/actions/runs/{run_id}",
        "sha": env.get("GITHUB_SHA", ""),
        "ref": env.get("GITHUB_REF_NAME", ""),
        "base": event.get("repository", {}).get("default_branch", "master"),
        "pr": None,
        "fork": False,
        "body": "",
    }
    pr = event.get("pull_request")
    if ctx["event"] == "pull_request" and pr:
        ctx.update(
            pr=pr["number"],
            title=pr.get("title", ""),
            url=pr.get("html_url", ""),
            body=pr.get("body") or "",
            sha=pr["head"]["sha"],
            ref=pr["head"]["ref"],
            base=pr["base"]["ref"],
            fork=(pr["head"].get("repo") or {}).get("full_name") != repo,
        )
    else:
        ctx["body"] = (event.get("head_commit") or {}).get("message", "")
    return ctx


def with_current_pr(event, current):
    """The event, with the pull request as the API has it now if the job fetched it: the event's copy is from the
    push, and the title or description may have been edited since."""
    if current and event.get("pull_request") and current.get("number") == event["pull_request"].get("number"):
        return {**event, "pull_request": current}
    return event


def header(ctx):
    sha7, commit = ctx["sha"][:7], f"{ctx['server']}/{ctx['repo']}/commit/{ctx['sha']}"
    if ctx["pr"]:
        title = f"## Preview build: #{ctx['pr']} {quiet(ctx['title'])}"
        where = f"`{ctx['ref']}` at [`{sha7}`]({commit}), into `{ctx['base']}`"
    else:
        title = f"## Preview build: `{ctx['ref']}` at `{sha7}`"
        how = "pushed" if ctx["event"] == "push" else "run by hand"
        where = f"[`{sha7}`]({commit}) on `{ctx['ref']}`, {how}; changes against `{ctx['base']}`"
    out = [MARKER, title, "", f"{where}. [Run {ctx['run_id']}]({ctx['run_url']})."]
    if ctx["fork"]:
        out += [
            "",
            (
                "This pull request comes from a fork, and a fork's run can't write to this repository: this report "
                "is only in the run's summary, with no comment on the pull request and no screenshots shown."
            ),
        ]
    return out


OUTCOMES = {"failure": "failed", "cancelled": "was cancelled", "skipped": "was skipped", "timed_out": "timed out"}


def downloads(ctx, artifacts, jobs):
    out = [
        "### Downloads",
        "",
        (
            "Unsigned debug builds of this commit, kept 7 days (downloads need a GitHub sign-in). Each has its own "
            "settings and sign-in, and never updates."
        ),
        "",
    ]
    for system in SYSTEMS:
        art = next(
            (
                a
                for a in artifacts
                if a["name"].startswith(APP) and a["name"].endswith(f"-{system}-preview") and not a.get("expired")
            ),
            None,
        )
        job = next((j for j in jobs if j.get("name") == f"Desktop App ({system})"), None)
        if art:
            link = f"{ctx['server']}/{ctx['repo']}/actions/runs/{ctx['run_id']}/artifacts/{art['id']}"
            out.append(
                f"- **{system}**: [{art['name']}]({link}) ({size(art.get('size_in_bytes', 0))}). {NOTES[system]}"
            )
        elif job and job.get("conclusion") not in (None, "success"):
            how = OUTCOMES.get(job["conclusion"], job["conclusion"].replace("_", " "))
            out.append(f"- **{system}**: no build; the job [{how}]({job['html_url']}).")
        elif job:
            out.append(f"- **{system}**: no build; the [job]({job['html_url']}) uploaded none.")
        else:
            out.append(f"- **{system}**: no build; the job didn't run.")
    return out


def changes(ctx, commits, files):
    out = ["### Changes", ""]
    if not commits and not files:
        return out + [f"Nothing new against `{ctx['base']}`."]
    plus, minus = sum(f.get("additions", 0) for f in files), sum(f.get("deletions", 0) for f in files)
    s = "" if len(commits) == 1 else "s"
    out += [
        f"{len(commits)} commit{s}, {len(files)} file{'' if len(files) == 1 else 's'} changed (+{plus} −{minus}).",
        "",
    ]
    for c in commits[:MAX_COMMITS]:
        subject = quiet(c["commit"]["message"].splitlines()[0] if c["commit"]["message"] else "")
        out.append(f"- [`{c['sha'][:7]}`]({c['html_url']}) {subject}")
    if len(commits) > MAX_COMMITS:
        out.append(f"- …and {len(commits) - MAX_COMMITS} more.")
    if not files:
        return out
    groups = group_files(files)
    out += ["", "| Area | Files | + | − |", "| --- | ---: | ---: | ---: |"]
    for name, label, fs, a, d in groups:
        out.append(f"| {name}{f' ({label})' if label else ''} | {len(fs)} | {a} | {d} |")
    out += ["", "<details><summary>Changed files</summary>", ""]
    for name, _, fs, _, _ in groups:
        out.append(f"**{name}**")
        out.append("")
        for f in fs[:MAX_FILES_PER_AREA]:
            status = {"added": " (new)", "removed": " (deleted)"}.get(f.get("status"), "")
            if f.get("status") == "renamed" and f.get("previous_filename"):
                status = f" (renamed from `{f['previous_filename']}`)"
            out.append(f"- `{f['filename']}`{status} +{f.get('additions', 0)} −{f.get('deletions', 0)}")
        if len(fs) > MAX_FILES_PER_AREA:
            out.append(f"- …and {len(fs) - MAX_FILES_PER_AREA} more.")
        out.append("")
    out.append("</details>")
    if len(files) >= 300:
        out += ["", "GitHub lists at most 300 changed files here; there may be more."]
    return out


def description(ctx):
    out = ["### Description", ""]
    body = re.sub(r"<!--.*?-->", "", ctx["body"], flags=re.DOTALL).strip()
    if not body:
        return out + ["No description." if ctx["pr"] else "No commit message."]
    if not ctx["pr"]:
        out += ["The head commit's message:", ""]
    text, cut = trim(body, MAX_DESCRIPTION_CHARS, MAX_DESCRIPTION_LINES)
    out.append(quote(quiet(text)))
    if cut:
        where = f"[the pull request]({ctx['url']})" if ctx["pr"] else "the commit"
        out += ["", f"Trimmed; the whole text is on {where}."]
    return out


def screenshots(ctx, shots, shots_artifact, images, publish, needs, files):
    out = ["### Screenshots", ""]
    if shots and images:
        out += ["The account panel's states (`npm run shots:account` in `viewer/`):", "", "<table><tr>"]
        for i, name in enumerate(shots):
            if i and i % 2 == 0:
                out.append("</tr><tr>")
            stem = name.rsplit(".", 1)[0]
            out.append(f'<td><img src="{images}/{name}" alt="{stem}" width="420"><br><code>{stem}</code></td>')
        return out + ["</tr></table>"]
    if shots:
        link = f"{ctx['server']}/{ctx['repo']}/actions/runs/{ctx['run_id']}/artifacts/{shots_artifact['id']}"
        why = {
            "fork": "A fork's run can't publish them to show here.",
            "read-only": "This run can't write to the repository, so they can't be shown here.",
        }.get(publish, "Publishing them to show here failed.")
        return out + [
            f"{len(shots)} screenshots of the account panel are in the [account-panel]({link}) artifact. {why}"
        ]
    if ctx["event"] != "pull_request":
        return out + ["None: the account panel is screenshotted on pull requests only."]
    if (needs.get("viewer") or {}).get("result") not in (None, "success"):
        return out + ["None: the Viewer Bundle job, which takes them, didn't finish."]
    if any(f["filename"].startswith("viewer/src/desktop/") for f in files):
        return out + ["None: the Viewer Bundle job uploaded no account panel screenshots."]
    return out + ["None: this pull request doesn't change the account panel (`viewer/src/desktop`)."]


def report(ctx, artifacts, jobs, commits, files, shots, images=None, publish="", needs=None):
    shots_artifact = next((a for a in artifacts if a["name"] == "account-panel" and not a.get("expired")), None)
    parts = [
        header(ctx),
        downloads(ctx, artifacts, jobs),
        changes(ctx, commits, files),
        description(ctx),
        screenshots(ctx, shots if shots_artifact else [], shots_artifact, images, publish, needs or {}, files),
    ]
    text = "\n\n".join("\n".join(p) for p in parts) + "\n"
    if len(text) > MAX_REPORT_CHARS:
        text = text[:MAX_REPORT_CHARS] + f"\n\n…cut to fit a comment; the [run]({ctx['run_url']}) has the rest.\n"
    return text


def folders_to_drop(existing, open_prs, current):
    """The top-level ci-previews folders to remove before writing `current` (pr-<N> or push-<sha7>): the current
    one (it is rebuilt with only this commit's folder), closed pull requests' and, on a push, older pushes'."""
    drop = []
    for name in sorted(existing):
        m = re.fullmatch(r"pr-(\d+)", name)
        if (
            name == current
            or (m and int(m[1]) not in open_prs)
            or (name.startswith("push-") and current.startswith("push-"))
        ):
            drop.append(name)
    return drop


def read_jsonl(path):
    if not path.exists():
        return []
    return [json.loads(line) for line in path.read_text().splitlines() if line.strip()]


def main(argv):
    if argv[:1] == ["prune"] and len(argv) >= 3:
        open_prs = {int(n) for n in argv[2].split(",") if n.strip()}
        existing = argv[4:] if argv[3:4] == ["--"] else argv[3:]
        for name in folders_to_drop(existing, open_prs, argv[1]):
            print(name)
        return 0
    if argv[:1] != ["report"] or len(argv) not in (2, 3):
        print(__doc__, file=sys.stderr)
        return 2
    data = Path(argv[1])
    event = json.loads(Path(os.environ["GITHUB_EVENT_PATH"]).read_text())
    pr_file = data / "pr.json"
    event = with_current_pr(event, json.loads(pr_file.read_text()) if pr_file.exists() else None)
    artifacts_file = data / "artifacts.json"
    artifacts = json.loads(artifacts_file.read_text()).get("artifacts", []) if artifacts_file.exists() else []
    shots = sorted(p.name for p in (data / "shots").glob("*.png")) if (data / "shots").is_dir() else []
    sys.stdout.write(
        report(
            context(os.environ, event),
            artifacts,
            read_jsonl(data / "jobs.jsonl"),
            read_jsonl(data / "commits.jsonl"),
            read_jsonl(data / "files.jsonl"),
            shots,
            images=argv[2] if len(argv) == 3 and argv[2] else None,
            publish=os.environ.get("PUBLISH", ""),
            needs=json.loads(os.environ.get("NEEDS") or "{}"),
        )
    )
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
