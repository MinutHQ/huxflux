//! What an agent's harness says about tokens, cost and limits, on its way to the hub.

use huxflux_harness::{Context, Output};
use huxflux_kernel::{Result, TurnId};
use huxflux_protocol::{
    HARNESS_LIMITS, HarnessLimits, TURN_CONTEXT, TURN_COST, TURN_TOKENS, TurnContext, TurnCost, TurnTokens,
};
use serde::Serialize;

use crate::{runner_buffer::Write, runner_commands::Tools, runner_program::Program};

#[derive(Default)]
pub(crate) struct Usage {
    /// The turn that numbers belong to. Some come after it has ended, such as from a helper it left running.
    turn: Option<TurnId>,
    context: Option<Context>,
    cost: Option<Spent>,
}

struct Spent {
    session: String,
    from_start: bool,
    sum: huxflux_protocol::Cost,
}

/// Numbers that count even when no turn runs.
pub(crate) fn is_usage(output: &Output) -> bool {
    matches!(output, Output::Tokens(_) | Output::Context(_) | Output::Limits(_))
}

async fn tell(tools: &Tools, kind: &'static str, content: &impl Serialize) -> Result<()> {
    // It ends a turn that costs too much, so it never waits for room.
    tools.buffer.add(Write::Event { kind, data: serde_json::to_value(content)? }).await
}

impl Usage {
    pub(crate) fn began(&mut self, turn: TurnId) {
        self.turn = Some(turn);
    }

    /// Call this for every output that `is_usage`.
    pub(crate) async fn read(&mut self, tools: &Tools, open: &Program, output: Output) -> Result<()> {
        match output {
            Output::Tokens(used) => {
                let Some(turn) = self.turn else { return Ok(()) };
                tell(tools, TURN_TOKENS, &TurnTokens { turn, used }).await
            }
            Output::Limits(pools) => {
                let (harness, account) = (open.harness.clone(), open.account);
                tell(tools, HARNESS_LIMITS, &HarnessLimits { harness, account, pools }).await
            }
            Output::Context(mut now) => {
                if let Some(sum) = now.cost.take() {
                    let (session, from_start) = (open.session.id().into(), open.from_start);
                    self.cost = Some(Spent { session, from_start, sum });
                }
                self.context = Some(now);
                Ok(())
            }
            _ => Ok(()),
        }
    }

    /// At the end of the turn, because these change with every step.
    pub(crate) async fn tell(&mut self, tools: &Tools) -> Result<()> {
        let Some(turn) = self.turn else { return Ok(()) };
        if let Some(Context { tokens, size, .. }) = self.context.take() {
            tell(tools, TURN_CONTEXT, &TurnContext { turn, tokens, size }).await?;
        }
        self.tell_cost(tools).await
    }

    pub(crate) async fn tell_cost(&mut self, tools: &Tools) -> Result<()> {
        let (Some(turn), Some(Spent { session, from_start, sum })) = (self.turn, self.cost.take()) else {
            return Ok(());
        };
        tell(tools, TURN_COST, &TurnCost { turn, session, from_start, sum }).await
    }
}
