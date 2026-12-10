"""Tests for preview_summary.py. CI runs them in the Lint job:
python3 -I -m unittest discover -s .github/scripts -p 'test_*.py'"""

import unittest

import preview_summary as ps

ENV = {
    "GITHUB_REPOSITORY": "o/r",
    "GITHUB_SERVER_URL": "https://github.com",
    "GITHUB_RUN_ID": "99",
    "GITHUB_SHA": "m" * 40,
    "GITHUB_REF_NAME": "184/merge",
}


def pr_event(fork=False, body="Adds a thing.\n\nCloses #1."):
    return {
        "repository": {"default_branch": "master"},
        "pull_request": {
            "number": 184,
            "title": "CI: preview builds",
            "html_url": "https://github.com/o/r/pull/184",
            "body": body,
            "head": {
                "sha": "abcdef1234567890",
                "ref": "ci/preview-builds",
                "repo": {"full_name": "someone/r" if fork else "o/r"},
            },
            "base": {"ref": "master"},
        },
    }


def pr_ctx(**kw):
    return ps.context(dict(ENV, GITHUB_EVENT_NAME="pull_request"), pr_event(**kw))


def push_ctx():
    event = {"repository": {"default_branch": "master"}, "head_commit": {"message": "Release 1.0\n\nNotes."}}
    return ps.context(dict(ENV, GITHUB_EVENT_NAME="push", GITHUB_SHA="1234567abc", GITHUB_REF_NAME="master"), event)


def artifact(name, id_, size=38_255_021):
    return {"id": id_, "name": name, "size_in_bytes": size, "expired": False}


BUILDS = [
    artifact("Actuaria-Studio-Essentials-pr184-abcdef1-macOS-preview", 1),
    artifact("Actuaria-Studio-Essentials-pr184-abcdef1-Windows-preview", 3),
]
JOBS = [
    {"name": "Desktop App (macOS)", "conclusion": "success", "html_url": "https://j/1"},
    {"name": "Desktop App (Linux)", "conclusion": "failure", "html_url": "https://j/2"},
    {"name": "Desktop App (Windows)", "conclusion": "success", "html_url": "https://j/3"},
]
SHOTS = ["1-signed-out.png", "2-signing-in.png", "3-signed-in.png", "4-error.png"]


def commit(sha, message):
    return {"sha": sha, "html_url": f"https://c/{sha}", "commit": {"message": message}}


def file(name, a=1, d=0, status="modified", **kw):
    return dict(filename=name, additions=a, deletions=d, status=status, **kw)


class Areas(unittest.TestCase):
    def test_area(self):
        cases = {
            "desktop/src-tauri/src/main.rs": "Desktop app",
            "viewer/src/desktop/Account.tsx": "Viewer",
            "src/main.rs": "hbench",
            "tests/cli.rs": "hbench",
            "Cargo.lock": "hbench",
            ".github/workflows/ci.yml": "CI",
            "docs/REFERENCE.md": "Docs",
            "README.md": "Docs",
            "desktop/README.md": "Desktop app",
            "scripts/e2e.sh": "Other",
            "srcfoo/x": "Other",
        }
        for path, want in cases.items():
            self.assertEqual(ps.area(path)[0], want, path)

    def test_group_files_sums_and_order(self):
        files = [
            file("scripts/x.sh", 1, 1),
            file("viewer/a.ts", 2, 3),
            file("desktop/b.rs", 5),
            file("viewer/c.ts", 4, 1),
        ]
        groups = ps.group_files(files)
        self.assertEqual([g[0] for g in groups], ["Desktop app", "Viewer", "Other"])
        viewer = groups[1]
        self.assertEqual([f["filename"] for f in viewer[2]], ["viewer/a.ts", "viewer/c.ts"])
        self.assertEqual(viewer[3:], (6, 4))


class Text(unittest.TestCase):
    def test_trim_keeps_short_text(self):
        self.assertEqual(ps.trim("a\nb", 100, 10), ("a\nb", False))

    def test_trim_by_lines_and_chars(self):
        self.assertEqual(ps.trim("a\nb\nc", 100, 2), ("a\nb", True))
        self.assertEqual(ps.trim("aaaa\nbbbb\ncccc", 11, 10), ("aaaa\nbbbb", True))

    def test_trim_one_long_line(self):
        text, cut = ps.trim("x" * 50, 10, 10)
        self.assertTrue(cut)
        self.assertEqual(text, "x" * 9 + "…")

    def test_trim_closes_an_open_code_block(self):
        text, cut = ps.trim("intro\n```sh\nmake\nmore\nlines", 100, 3)
        self.assertTrue(cut)
        self.assertEqual(text, "intro\n```sh\nmake\n```")

    def test_quiet_mentions(self):
        self.assertEqual(ps.quiet("thanks @luiyen, see a@b.c and `@x`"), "thanks @\u200bluiyen, see a@b.c and `@x`")

    def test_quote(self):
        self.assertEqual(ps.quote("a\n\nb"), "> a\n>\n> b")


class Context(unittest.TestCase):
    def test_pull_request(self):
        ctx = pr_ctx()
        self.assertEqual(
            (ctx["pr"], ctx["sha"], ctx["ref"], ctx["base"], ctx["fork"]),
            (184, "abcdef1234567890", "ci/preview-builds", "master", False),
        )

    def test_the_current_title_and_description(self):
        event = pr_event()
        now = dict(event["pull_request"], title="Edited title", body="Edited body.")
        ctx = ps.context(dict(ENV, GITHUB_EVENT_NAME="pull_request"), ps.with_current_pr(event, now))
        self.assertEqual((ctx["title"], ctx["body"]), ("Edited title", "Edited body."))
        self.assertIs(ps.with_current_pr(event, None), event)
        self.assertIs(ps.with_current_pr(event, dict(now, number=1)), event)

    def test_fork(self):
        self.assertTrue(pr_ctx(fork=True)["fork"])

    def test_push_uses_the_head_commit_message(self):
        ctx = push_ctx()
        self.assertEqual((ctx["pr"], ctx["sha"], ctx["body"]), (None, "1234567abc", "Release 1.0\n\nNotes."))


class Report(unittest.TestCase):
    def build(self, ctx=None, artifacts=BUILDS, shots=(), **kw):
        return ps.report(
            ctx or pr_ctx(),
            list(artifacts),
            JOBS,
            [commit("a" * 40, "desktop: Continue with GitHub\n\nbody"), commit("b" * 40, "viewer: thanks @luiyen")],
            [
                file("desktop/x.rs", 10, 2),
                file("viewer/src/pages/Jobs.tsx", 3, 1, "renamed", previous_filename="viewer/A.tsx"),
            ],
            list(shots),
            **kw,
        )

    def test_header_downloads_changes_description(self):
        md = self.build()
        self.assertTrue(md.startswith(ps.MARKER + "\n## Preview build: #184 CI: preview builds\n"))
        self.assertIn(
            "`ci/preview-builds` at [`abcdef1`](https://github.com/o/r/commit/abcdef1234567890), into `master`", md
        )
        self.assertIn(
            "[Actuaria-Studio-Essentials-pr184-abcdef1-macOS-preview](https://github.com/o/r/actions/runs/99/artifacts/1) (38.3 MB)",
            md,
        )
        self.assertIn("xattr -d com.apple.quarantine", md)
        self.assertIn("- **Linux**: no build; the job [failed](https://j/2).", md)
        self.assertIn("/artifacts/3) (38.3 MB). Installing it replaces an installed", md)
        self.assertIn("2 commits, 2 files changed (+13 −3).", md)
        self.assertIn("- [`aaaaaaa`](https://c/" + "a" * 40 + ") desktop: Continue with GitHub", md)
        self.assertIn("viewer: thanks @\u200bluiyen", md)
        self.assertIn("| Desktop app (`desktop/`) | 1 | 10 | 2 |", md)
        self.assertIn("- `viewer/src/pages/Jobs.tsx` (renamed from `viewer/A.tsx`) +3 −1", md)
        self.assertIn("### Description\n\n> Adds a thing.\n>\n> Closes #1.", md)
        self.assertIn("None: this pull request doesn't change the account panel", md)

    def test_long_lists_are_capped(self):
        commits = [commit(f"{i:040d}", f"change {i}") for i in range(ps.MAX_COMMITS + 5)]
        files = [file(f"viewer/f{i}.ts") for i in range(ps.MAX_FILES_PER_AREA + 2)]
        md = ps.report(pr_ctx(), BUILDS, JOBS, commits, files, [])
        self.assertIn("- …and 5 more.", md)
        self.assertIn("- …and 2 more.", md)
        self.assertNotIn(f"change {ps.MAX_COMMITS}\n", md)

    def test_long_description_is_trimmed(self):
        ctx = pr_ctx(body="line\n" * 500)
        md = ps.report(ctx, BUILDS, JOBS, [], [], [])
        self.assertEqual(md.count("> line"), ps.MAX_DESCRIPTION_LINES)
        self.assertIn("Trimmed; the whole text is on [the pull request](https://github.com/o/r/pull/184).", md)

    def test_html_comments_and_empty_description(self):
        md = ps.report(pr_ctx(body="<!-- template -->\n"), BUILDS, JOBS, [], [], [])
        self.assertIn("### Description\n\nNo description.", md)
        self.assertIn("Nothing new against `master`.", md)

    def test_no_build_at_all(self):
        md = ps.report(pr_ctx(), [], [], [], [], [])
        for system in ps.SYSTEMS:
            self.assertIn(f"- **{system}**: no build; the job didn't run.", md)

    def test_screenshots_published(self):
        md = self.build(
            artifacts=BUILDS + [artifact("account-panel", 7, 1000)], shots=SHOTS, images="https://raw/x/pr-184/abcdef1"
        )
        self.assertIn('<img src="https://raw/x/pr-184/abcdef1/1-signed-out.png" alt="1-signed-out" width="420">', md)
        self.assertEqual(md.count("<img "), 4)
        self.assertEqual(md.count("</tr><tr>"), 1)

    def test_screenshots_of_a_fork(self):
        md = self.build(
            ctx=pr_ctx(fork=True), artifacts=BUILDS + [artifact("account-panel", 7, 1000)], shots=SHOTS, publish="fork"
        )
        self.assertNotIn("<img", md)
        self.assertIn(
            "4 screenshots of the account panel are in the [account-panel](https://github.com/o/r/actions/runs/99/artifacts/7) artifact.",
            md,
        )
        self.assertIn("A fork's run can't publish them to show here.", md)
        self.assertIn("This pull request comes from a fork", md)

    def test_fork_without_screenshots_says_why_there_is_no_comment(self):
        md = ps.report(pr_ctx(fork=True), BUILDS, JOBS, [], [], [], publish="fork")
        self.assertIn("no comment on the pull request and no screenshots shown", md)
        self.assertNotIn("comes from a fork", self.build())

    def test_screenshots_publish_failed(self):
        md = self.build(artifacts=BUILDS + [artifact("account-panel", 7, 1000)], shots=SHOTS, publish="failed")
        self.assertIn("Publishing them to show here failed.", md)

    def test_screenshots_without_their_artifact_are_ignored(self):
        md = self.build(shots=SHOTS, images="https://raw/x")
        self.assertNotIn("<img", md)

    def test_viewer_job_failed(self):
        md = self.build(needs={"viewer": {"result": "failure"}})
        self.assertIn("None: the Viewer Bundle job, which takes them, didn't finish.", md)

    def test_desktop_changed_but_no_screenshots(self):
        md = ps.report(pr_ctx(), BUILDS, JOBS, [], [file("viewer/src/desktop/Account.tsx")], [])
        self.assertIn("None: the Viewer Bundle job uploaded no account panel screenshots.", md)

    def test_push(self):
        md = ps.report(push_ctx(), BUILDS, JOBS, [], [], [])
        self.assertIn("## Preview build: `master` at `1234567`", md)
        self.assertIn("pushed; changes against `master`", md)
        self.assertIn("The head commit's message:\n\n> Release 1.0\n>\n> Notes.", md)
        self.assertIn("None: the account panel is screenshotted on pull requests only.", md)

    def test_fits_a_comment(self):
        files = [file("x/" + "y" * 200 + str(i)) for i in range(400)]
        md = ps.report(pr_ctx(), BUILDS, JOBS, [], files, [])
        self.assertLessEqual(len(md), 65536)


class Prune(unittest.TestCase):
    def test_closed_prs_and_the_current_folder(self):
        existing = ["README.md", "pr-182", "pr-184", "pr-190", "push-1234567"]
        self.assertEqual(ps.folders_to_drop(existing, {184, 190}, "pr-184"), ["pr-182", "pr-184"])

    def test_a_push_replaces_older_pushes(self):
        existing = ["pr-184", "push-1234567", "push-89abcde"]
        self.assertEqual(ps.folders_to_drop(existing, {184}, "push-fedcba9"), ["push-1234567", "push-89abcde"])

    def test_nothing_to_drop(self):
        self.assertEqual(ps.folders_to_drop([], set(), "pr-1"), [])


if __name__ == "__main__":
    unittest.main()
