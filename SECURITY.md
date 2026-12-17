# Security policy

open-prompts handles API keys and stores your chat history, so security reports are welcome.

## Reporting a vulnerability

Please **don't open a public issue** for a security problem. Report it privately through
GitHub instead: open the repository's **Security** tab and choose **Report a vulnerability**.

Include what you found, how to reproduce it, and the version or commit you tested. You should
get a reply within a week.

## What counts

Especially:

- an API key reaching the screen, the exchange log, an export, an error message or
  **Copy as curl** unmasked;
- anything sent to a provider that the request preview didn't show;
- the config file, history database or exports being readable by other users on the machine;
- a way for a pull request from a fork to reach this repository's Actions secrets.

Only the latest commit on `main` and the latest release are supported.
