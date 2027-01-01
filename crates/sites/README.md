# sites

Where an agent may act as the user, in the user's own Chrome. [009](../../plans/009-browser-control.md#the-users-browser) explains why, and [`chrome`](../chrome) carries it out.

**Owns:** the sites that the user allowed, for each agent and computer. Tables start with `sites_`.

**Public surface**

| Item | What it does |
|---|---|
| `use_site` | What an agent may use now. For a new site, the user is asked. Only for an agent whose [access](../profiles) says `chrome`. |
| `forget_site` | Takes one back, from the agent's next command on. Only for the user. |
| `allowed_sites` | What the user allowed an agent |
| `tools` | The tool `use_site`, which the agent's machine calls before each command in the browser |
| `routes` | The API |

**API:** `/v1/agents/{id}/sites`, and `/v1/machines/{id}/chrome` to connect the user's Chrome on a computer. The computer's runner answers for that, so it has to be connected. Nothing about it is saved here.

**Events:** `site.allowed` and `site.forgotten`, about `agent:<id>`. A request is an `approval.requested` of [policy](../policy) with the action `use_site`.

- **Agents aren't told about the tool,** because their machine calls it for them. One who finds it gets no more than that: the same question to the user.
- **Only whole sites on the internet:** `https://example.com`, never a page, a local address or a part of a name.
- **If `use_site` is set to never,** sites that were allowed before don't count either.
- **The hub never hears** which pages an agent opens or what they say, only the site that it asks for.
