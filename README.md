<p align="center">
  <img src="desktop/assets/icon.svg" width="96" alt="hbench logo">
</p>

<h1 align="center">hbench</h1>

<p align="center">
  The open-source benchmark engine by <a href="https://actuaria.io"><b>actuaria.io</b></a>
</p>

<p align="center">
  <b>Benchmark AI agents on real-world tasks.</b><br>
  Coding, data analysis, finance, legal, insurance and more. Every trial runs in its own Docker container and is scored automatically.
</p>

<h4 align="center">
  <a href="https://actuaria.io">actuaria.io</a> |
  <a href="https://nodeq.tech/docs">Docs</a> |
  <a href="https://discord.gg/5b6wCn5sEK">Discord</a> |
  <a href="https://github.com/Actuaria-io/hbench/releases">Releases</a> |
  <a href="https://github.com/Actuaria-io/hbench/issues">Issues</a> |
  <a href="https://www.patreon.com/actuaria">Patreon</a>
</h4>

<p align="center">
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-Apache--2.0-blue.svg" alt="Apache-2.0 license"></a>
  <a href="https://github.com/Actuaria-io/hbench/releases/latest"><img src="https://img.shields.io/github/v/release/Actuaria-io/hbench?label=release&color=brightgreen" alt="Latest release"></a>
  <a href="https://github.com/Actuaria-io/hbench/actions/workflows/ci.yml"><img src="https://github.com/Actuaria-io/hbench/actions/workflows/ci.yml/badge.svg" alt="CI"></a>
  <a href="https://discord.gg/5b6wCn5sEK"><img src="https://img.shields.io/badge/chat-Discord-5865F2.svg" alt="Discord"></a>
  <a href="https://www.patreon.com/actuaria"><img src="https://img.shields.io/badge/sponsor-Patreon-F96854.svg?logo=patreon&logoColor=white" alt="Sponsor on Patreon"></a>
</p>

<img src="docs/images/new-run.png" width="100%" alt="Actuaria Studio: pick a domain, then a dataset and an agent to benchmark">

## Introduction

**hbench** measures how well AI agents do real work. Pick a dataset, an agent and a model: hbench runs each task in
an isolated container, scores the result, and keeps a full record of what the agent did, so you see not just how many
tasks it solved but how it got there.

It powers [Actuaria](https://actuaria.io), and runs just as well on its own, from your terminal or the desktop app.

## Features

- **Benchmarks beyond code**: datasets for coding, data analysis, finance, legal, healthcare, customer support,
  security, underwriting, claims and actuarial work.
- **Harbor compatible**: tasks use the [Harbor](https://github.com/harbor-framework/harbor) task layout
  (`task.toml`, `instruction.md`, `environment/`, `tests/`), so a dataset that runs with Harbor runs with hbench.
- **Bring your own agent**: Claude Code, Codex, Gemini CLI, Cursor, Copilot, opencode, Aider, OpenHands and
  [more](#agents), with a hosted model or [your own model server](https://nodeq.tech/docs/how-to/local-model-server).
- **Isolated and scored**: every trial gets its own Docker container, and a verifier scores it when the agent is done.
- **See how it got there**: the viewer shows each trial's trajectory, a map of its steps, timing, tokens and cost,
  the verifier's output and the files it left behind.
- **Runs at scale**: run tasks in parallel, repeat each one to measure variance, and resume a job you stopped.
- **Write your own tasks**: scaffold a task, validate it, and review it against a rubric before you publish it.
- **Desktop app**: [Actuaria Studio Essentials](desktop/README.md) puts the viewer in a native window.

## Getting started

You need Docker, on Linux, macOS or Windows.

```bash
curl -fsSL https://github.com/Actuaria-io/hbench/releases/latest/download/install.sh -o hbench-install.sh && sh hbench-install.sh
```

Then run a benchmark and open the results:

```bash
hbench run     # pick a dataset, tasks, agent and model
hbench view    # see the results in your browser
```

`hbench run` asks for a key when the agent you pick has none, and can use your Claude or ChatGPT plan instead. The
`oracle` agent runs each task's reference solution and needs no key.

To set up Claude Code beforehand, export an Anthropic API key or a token from your Claude subscription (Pro or Max),
then pick `claude-code`:

```bash
# An API key
export ANTHROPIC_API_KEY=sk-ant-...

# Or your Claude subscription: `claude setup-token` prints a long-lived token
export CLAUDE_CODE_OAUTH_TOKEN=sk-ant-oat...

hbench run
```

If both are set, the API key is used. Set `CLAUDE_FORCE_OAUTH=1` to use the subscription token instead.

To run Codex with your ChatGPT plan, sign in with `codex login` and `export CODEX_FORCE_AUTH_JSON=1`.

Other agents need their own key (see [Agents](#agents)). Every run is saved in `jobs/`, and `hbench update`
installs the newest release.

<details>
<summary><b>Windows (experimental)</b></summary>

<br>

Download `hbench-<version>-x86_64-pc-windows-msvc.zip` from the
[latest release](https://github.com/Actuaria-io/hbench/releases/latest) and put `hbench.exe` on your `PATH`. It needs
Docker Desktop running Linux containers. hbench's own tests pass on Windows, but no trial has been run there
yet. Windows files have no execute bit, so `hbench datasets pack` there marks a file executable when it starts
with `#!`. A task with symlinks needs Developer Mode to download.

</details>

<details>
<summary><b>Verify the install script</b></summary>

<br>

The script checks the archive it downloads against the release's `SHA256SUMS`. To check the script itself
before running it, download it, check it against `SHA256SUMS` and read it:

```bash
curl -fsSLO https://github.com/Actuaria-io/hbench/releases/latest/download/install.sh
curl -fsSLO https://github.com/Actuaria-io/hbench/releases/latest/download/SHA256SUMS
grep ' install.sh$' SHA256SUMS | sha256sum -c    # macOS: shasum -a 256 -c
less install.sh
sh install.sh
```

</details>

<details>
<summary><b>Build from source</b></summary>

<br>

```bash
cargo install --path .
```

</details>

## Documentation

Read the [full docs](https://nodeq.tech/docs). Good places to start:

- [Run your first arena on your machine](https://nodeq.tech/docs/get-started/first-local-run)
- [Read your result](https://nodeq.tech/docs/get-started/read-your-result)
- [Use a local model server](https://nodeq.tech/docs/how-to/local-model-server)
- [Agents](https://nodeq.tech/docs/reference/agents) and the [hbench command line](https://nodeq.tech/docs/reference/hbench-cli)
- [Troubleshooting](https://nodeq.tech/docs/troubleshooting)

## Usage

```bash
# Run
hbench run                                                # interactive
hbench run -p examples/tasks/hello-world                  # a local task
hbench run -d terminal-bench@2.0.1 \
  -a claude-code -m anthropic/claude-opus-5-5             # a dataset, with Claude Code
hbench run -c job.yaml                                    # from a job config (YAML/JSON)

# Results
hbench view                                               # web viewer
hbench jobs summary -p jobs/<job>
hbench jobs resume -p jobs/<job>

# Tasks and datasets
hbench init <org/name>                                    # a new task
hbench tasks check -p <tasks>                             # validate tasks: config, files, tests
hbench check <tasks>                                      # review tasks against a rubric, with claude-code
hbench datasets list|download

# Other
hbench agents list                                        # every agent
hbench agents schema <agent>                              # an agent's options
hbench --help
```

Useful options: `-l 5` runs only 5 tasks, `-k 3` runs each task 3 times, `-n 4` runs 4 at a time.

## Agents

| Agent | What it runs | Example model (`-m`) | Key |
|---|---|---|---|
| `claude-code` | Claude Code | `anthropic/claude-opus-5-5` | `ANTHROPIC_API_KEY` |
| `codex` | OpenAI Codex CLI | `openai/gpt-6.1-sol` | `OPENAI_API_KEY` |
| `gemini-cli` | Google Gemini CLI | `google/gemini-3-pro` | `GEMINI_API_KEY` |
| `deepseek-harness` | DeepSeek's harness ([dsh](https://github.com/deepseek-ai/deepseek-harness)) | `deepseek/deepseek-v4-flash` | `DEEPSEEK_API_KEY` |
| `cursor-cli` | Cursor CLI | `<provider>/<model>` | `CURSOR_API_KEY` |
| `copilot-cli` | GitHub Copilot CLI | `<provider>/<model>` | `GITHUB_TOKEN` |
| `opencode` | opencode | `<provider>/<model>` | the provider's key |
| `aider` | Aider | `<provider>/<model>` | the provider's key |
| `openhands` | OpenHands | `<provider>/<model>` | the provider's key |
| `oracle` | Each task's reference solution, to check the tasks | | |
| … and a lot more | `hbench agents list` | | |

## Community and contributing

- Questions and help: [#support on Discord](https://discord.gg/5b6wCn5sEK)
- New releases: [#announcements on Discord](https://discord.gg/dEvy6DCMTn)
- Bugs and feature requests: [GitHub issues](https://github.com/Actuaria-io/hbench/issues)
- The full reference: [docs/REFERENCE.md](docs/REFERENCE.md)
- Adding an agent: [docs/ADDING_AN_AGENT.md](docs/ADDING_AN_AGENT.md)
- Making a release (Actions → Release → Run workflow → pick bump → approve): [docs/RELEASING.md](docs/RELEASING.md)

hbench is built and maintained by [Actuaria](https://actuaria.io). See the
[contributors graph](https://github.com/Actuaria-io/hbench/graphs/contributors) for everyone who has contributed.

## Support the project

hbench and [Actuaria Studio Essentials](desktop/README.md) are free. If they are useful to you, you can support
their development on [Patreon](https://www.patreon.com/actuaria).

## License

hbench is released under the Apache-2.0 license. See [LICENSE](LICENSE).
