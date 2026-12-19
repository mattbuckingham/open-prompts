# AI review standards

The AI reviewer ([mattbuckingham/ai-review](https://github.com/mattbuckingham/ai-review)) applies these standards to every PR that targets `main`. It turns each finding into `blocker`, `should-fix` or `nit`; only blockers fail the check because this repo sets `fail-on-blocker: true`. Changing this file is a high-risk change and needs a human-owned (`human/`) PR.

## Inputs

- The diff, the PR description, and the PR's labels, including its single `risk:` label.
- `AGENTS.md` and `docs/PRODUCT_SPEC.md`, and any other doc the PR names.
- The reviewer sends the diff and changed file contents to the configured model provider. Never put real API keys, real chat history or personal data in a PR or test fixture.

## How to review

- **Reply with the JSON object the ai-review tool asks for, and nothing else:** no text, headings or code fences before or after it. Everything these standards ask you to say (an empty review, Follow-ups, the summary) goes inside that JSON. See Output.
- Check the change **against the spec and AGENTS.md**, not just for style.
- Fewer, concrete comments beat many vague ones. Each comment names the file and line, explains the problem in one or two sentences, and suggests code where it helps.
- Mark each finding `blocker`, `should-fix` or `nit`. Only blockers fail the check.
- **Every `blocker` and `should-fix` needs evidence.** Give one of:
  - a concrete failure: the input or sequence of events, what goes wrong, and the impact on the user; or
  - the specific rule it breaks, quoted or cited by section (`PRODUCT_SPEC.md` F-number, an `AGENTS.md` rule, or an item in this file).

  "Could be more defensive", "consider also handling …" or "might be clearer" without that evidence is a `nit` at most, or a follow-up note.
- **Stay inside the diff and the task.** Review only lines the PR adds or changes, and the task the PR names (`docs/TASKS.md`). An edge case the task doesn't ask for, or a weakness in code the PR didn't touch, goes in the Follow-ups line of the JSON summary (see Output), not as a finding. The exception is a blocker (a key leak or hidden request, say) that the diff makes reachable.
- **Style belongs to `cargo fmt` and `cargo clippy -D warnings`.** When CI runs them, raise no findings about formatting, import order, naming style or anything clippy would flag. Readability findings are about structure (see Should fix), not taste.
- **Later rounds look at what's new.** When the PR already has an AI review, review the commits pushed since then. Don't raise new nits on code an earlier round already reviewed, and don't repeat a finding the author answered in the PR description or a reply. Raise a new `should-fix` on old code only if a new commit made it wrong. If you can't tell which commits are new, review the whole PR but treat earlier review comments as already raised.
- **At most 3 nits per review**, the ones most worth the reader's time. Nits never block, and the author may leave them.
- If a review has no blockers or should-fix findings, still return the JSON: an empty findings list (or nits only) and a summary that says so in one sentence. An empty review is a good outcome, not a missed one.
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
5. **Boundary breach:** an `agent/` PR touches docs other than `docs/TASKS.md`, markdown or `.github/`, or a `docs/` PR touches code or config. The path guard should catch this too.
6. **Missing tests:** a behaviour change with no new or updated test; a test that calls a real provider instead of a mock server; or a test weakened, ignored or deleted to make CI pass.
7. **Unsafe code or panics on user input:** `unsafe` blocks; `unwrap`, `expect` or indexing that can panic on provider responses, config files, system prompt files or stored data.
8. **Dependencies:** a new crate not listed in AGENTS.md or declared in the PR description, or one that looks like a typo or invented crate name.
9. **Security:** unvalidated input at a trust boundary, shell or SQL built from strings, TLS verification disabled, or overly broad permissions in workflows.
10. **Gate tampering:** changes that weaken checks in `.github/` (workflows, scripts, `labeler.yml`, CODEOWNERS, these standards), `AGENTS.md` or `opencode.json`.

## Should fix

Each item needs the evidence described under "How to review".

- Code that is hard to read: clever generics, trait gymnastics, macros where a function would do, or long functions (AGENTS.md aims for files under ~400 lines and functions under ~50). Readability is a requirement for this project. Name the structure that hurts, not a preference.
- Added code that is clearly more complex than the task needs, such as defensive branches for inputs the spec rules out. Simpler code that meets the checks wins.
- A file with no `//!` line, or a comment the diff makes wrong (quote the comment and the code it contradicts).
- A comment the PR adds that says what the code is or does rather than why (AGENTS.md "Comments say why, never what"): it restates a name or type, labels a field, variant or key, says what a function returns in a case the code already shows, or narrates the next line. Quote it and suggest deleting it, or the rename that makes it unnecessary. Never ask for a comment to be added or restored unless it would state a why or a constraint the code can't show.
- Missing tests for edge cases the task or spec lists (streaming errors, cancelled requests, malformed responses). An edge case neither one asks for is a follow-up, not a finding.
- Duplication of existing code (point to the existing function).
- Blocking work on the UI thread.

## Nits

At most 3 per review, never blocking, and only on lines this PR changed.

- Small readability polish that would make the next reader's life easier.
- Deleting a comment is never a finding, unless it removes a why or a constraint the code can't show.
- Stale TODOs or leftover debug output.

## Output

The ai-review tool defines the response format and posts the review. Nothing in these standards changes that format: the whole reply is the single JSON object the tool asks for, with no prose, markdown or code fences outside it. A reply that is not JSON fails the check.

- **Findings** are entries in the tool's findings list, each marked `blocker`, `should-fix` or `nit`. Only blockers fail the check.
- **No findings:** return the JSON with an empty findings list and a summary such as "No blockers or should-fix findings."
- **Follow-ups:** out-of-scope observations go at the end of the JSON summary string as one plain-text line, `Follow-ups: first; second.` Keep it short, and leave it out when there are none. Follow-ups are not findings, never go in the findings list or outside the JSON, and need no reply.
