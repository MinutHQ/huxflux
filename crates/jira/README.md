# jira

Jira Cloud, behind the standard in [trackers](../trackers). Only the hub knows this crate.

It needs the address of the site, the email address of an account and an API token of that account.

- Texts are trees of parts. `jira_documents.rs` reads them as Markdown, and writes plain paragraphs, so that nothing in a comment can notify people.
- An issue moves through a transition. One that isn't possible from where the issue is now, or needs more fields, is refused and shown.
- There is no state for "won't be done". Such an issue counts as done, unless the user names the state.
- A comment can't be sent under a chosen ID, so after a lost answer the hub looks for the same text.

`tests/` uses a server on the same computer that answers in the form of the JavaScript package `jira.js`, 6.6.0. **The real service was never contacted.** Jira Data Center has another API and isn't supported.
