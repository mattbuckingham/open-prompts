# AI review standards

The AI reviewer ([mattbuckingham/ai-review](https://github.com/mattbuckingham/ai-review)) applies these standards to every PR that targets `main`. It turns each finding into `blocker`, `should-fix` or `nit`; only blockers fail the check because this repo sets `fail-on-blocker: true`. Changing this file is a high-risk change and needs a human-owned (`human/`) PR.

## Inputs

- The diff, the PR description, and the PR's labels, including its single `risk:` label.
- `AGENTS.md` and `docs/PRODUCT_SPEC.md`, and any other doc the PR names.
- The reviewer sends the diff and changed file contents to the configured model provider. Never put real API keys, real chat history or personal data in a PR or test fixture.

## How to review

- Check the change **against the spec and AGENTS.md**, not just for style.
- Fewer, concrete comments beat many vague ones. Each comment names the file and line, explains the problem in one or two sentences, and suggests code where it helps.
- Mark each finding `blocker`, `should-fix` or `nit`. Only blockers fail the check.
- Don't comment on formatting or lints that `cargo fmt` and `cargo clippy -D warnings` already enforce in CI.
- The `## Blockers`, `## Should fix` and `## Nits` sections are the prompt sections the ai-review tool reads; renaming them changes the prompt.
- Scale depth to the tier:
  - `risk: high`: review every line.
  - `risk: medium`: logic, tests and spec fit.
  - `risk: low`: a quick pass for anything misplaced.

## Blockers

1. **Hidden requests:** anything sent to a provider that the user could not have seen in the request preview: injected system text, extra parameters, automatic retries, silent rewrites of the history, or a preview built by different code from the request actually sent.
2. **Key leaks:** an API key in code, logs, the raw exchange log, error messages, test output, `copy as curl` output or the SQLite database; or a key value printed by any command.
3. **Privacy:** telemetry, analytics or any network call other than the provider request the user sent.
4. **Spec drift:** an `agent/` PR changes behaviour that the spec on `main` doesn't describe. The fix is a `docs/` PR to the spec first, not a code workaround.
5. **Boundary breach:** an `agent/` PR touches docs, markdown or `.github/`, or a `docs/` PR touches code or config. The path guard should catch this too.
6. **Missing tests:** a behaviour change with no new or updated test; a test that calls a real provider instead of a mock server; or a test weakened, ignored or deleted to make CI pass.
7. **Unsafe code or panics on user input:** `unsafe` blocks; `unwrap`, `expect` or indexing that can panic on provider responses, config files, system prompt files or stored data.
8. **Dependencies:** a new crate not listed in AGENTS.md or declared in the PR description, or one that looks like a typo or invented crate name.
9. **Security:** unvalidated input at a trust boundary, shell or SQL built from strings, TLS verification disabled, or overly broad permissions in workflows.
10. **Gate tampering:** changes that weaken checks in `.github/` (workflows, scripts, `labeler.yml`, CODEOWNERS, these standards), `AGENTS.md` or `opencode.json`.

## Should fix

- Code that is hard to read: clever generics, trait gymnastics, macros where a function would do, or long functions. Readability is a requirement for this project.
- Missing doc comments on public items or modules.
- Missing edge-case tests (streaming errors, cancelled requests, malformed responses).
- Duplication of existing code (point to the existing function).
- Blocking work on the UI thread.

## Nits

- Small readability polish that would make the next reader's life easier.
- Comments that restate the code instead of explaining why.
- Stale TODOs or leftover debug output.

## Output

The ai-review tool defines the response format and posts the review. Findings are `blocker`, `should-fix` or `nit`; only blockers fail the check.
