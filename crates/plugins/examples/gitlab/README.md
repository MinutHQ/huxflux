# GitLab

Follows, opens and merges merge requests on gitlab.com or a GitLab of your own. It is an example for authors, and also the plugin to use. It isn't part of the hub's program, and is off until you approve it.

## Set it up

It needs Node 22.21 or newer. In these calls, `…` is `/v1/plugins/huxflux.gitlab`.

1. `POST /v1/plugins {"from": "/full/path/to/gitlab"}`
2. For your own GitLab: `POST … {"address": "https://gitlab.example.com"}`. A port and a path are fine. Without `https`, only one on this computer is accepted.
3. `POST …/approve {"copy": "…"}`, with what `GET /v1/plugins` shows as waiting. It also shows the link for the next step.
4. `POST … {"secrets": {"GITLAB_TOKEN": "…"}}`

| To | Token |
|---|---|
| follow merge requests | Scope `read_api` |
| open, change and merge them too | Scope `api`, which may do everything you may |
| reach one project only | A project access token with the role Developer. Its merge requests are opened by a bot |

The hub keeps the token like every other key. Agents never see it. It goes only to the address that you approved.

Remotes are found by that address. Over SSH, the name of the computer must be the same.

## What is in here

| File | What it does |
|---|---|
| `main.ts` | Reads the hub's questions and answers them |
| `api.ts` | Sends requests, follows moved projects, and counts what is used of the limit |
| `gitlab.ts`, `huxflux.ts` | What GitLab says, and what the hub wants to know |
| `pulls.ts` | Projects, what changed, and opening |
| `details.ts`, `checks.ts` | Comments and reviews, and checks and why it can't be merged |
| `merging.ts` | What a merge needs, and merging |
| `review.ts` | Drafts, asking for a review again, and deleting a branch |

It is in TypeScript because Node runs that as it is, and the types show at a glance how one side is translated to the other.

## What it costs

One request to learn that nothing changed. Three for a merge request with checks, and up to seven with comments, reviews and a pipeline for the result of the merge, or more if its lists are long. GitLab's free plan allows 100 in a minute, of which the hub uses about a fifth in the background.

## Traps

- **GitLab has no time for "requested changes".** It comes from the note that GitLab writes about it.
- **A pipeline can be for an older commit,** or for the result of the merge. Its checks count only if they are for the newest commit.
- **A job that may fail** counts as skipped when it fails.
- **Whether something can be merged** is worked out when someone looks. The first answer can be `unknown`.
- **Of very many comments,** it reads the first 100 and the newest 900.
- **Of work from many new forks at once,** it lists those it can learn the name of with 30 requests, and says that the list isn't complete.

- **There is no merge past the requirements.** GitLab's API has none, so apps don't offer it.
- **A merge train is never left out.** The usual way to merge goes past it without a word in many versions of GitLab, so the plugin looks first and adds the merge request to the train.
- **Only one reason at a time.** GitLab says one thing that stands in the way. Once that is solved, the next can show.
- **401 for a merge** means that you may not merge there. The token is fine.
- **A draft is a word in the title.** To make one ready, the plugin removes it.
- **Deleting a branch** can't be tied to its commit. The plugin looks right before, but a push in that moment would be lost.

## Not from the documentation

It was made from GitLab's documentation and never ran against a real GitLab. These parts are from memory: the words of GitLab's own notes, links to a note, the status when a merge request exists already, "Draft:" in a title, and pipelines for the result of a merge.
