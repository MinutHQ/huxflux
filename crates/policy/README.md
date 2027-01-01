# policy

Decides what agents may do. The rules are explained in [003](../../plans/003-projects-and-terminology.md#what-a-leader-may-do-without-asking).

**Owns:** levels per action (default, project, agent), grants from conversation, and questions to the user. Tables start with `policy_`.

**Public surface**

| Item | What it does |
|---|---|
| `authorize` | May this agent do exactly this now? Asks the user if needed. Must run in the same transaction as the action. |
| `record_grant`, `revoke_grant` | Permission the user gave in conversation, and taking it back |
| `set_level`, `apply_preset` | Change the policy. An agent can only make its own stricter. |
| `copy_levels` | A started agent may never do more than the one that started it. Grants stay with the agent the user gave them to. |
| `answer_request` | The user's answer to a question. `agents` offers it as `answer_approval`, which also tells the agent. |
| `level_for`, `levels_for`, `active_grants`, `waiting_requests` | Reads |

**API:** `/v1/policy`, `/v1/approvals` and `/v1/grants`, for clients only. A scope is written as `default`, a project ID or an agent ID.

**Events:** `policy.changed`, `grant.recorded`, `grant.revoked`, `approval.requested`, `approval.answered`, `approval.closed`.

**The caller must provide the truth.** `Subject`, `Evidence` and `passed_gates` have to come from the hub's own records, never from what an agent claims.

Policy doesn't know which agents and projects exist, so a level can be set for an ID that is never used.

**`use_site` is always asked,** or never allowed. It lets an agent act as the user in their [Chrome](../sites), so no level, preset or grant answers it in advance.

Limits on workers and tokens are in [agents](../agents), which every start goes through.
