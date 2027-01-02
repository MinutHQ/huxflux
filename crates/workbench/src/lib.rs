//! What the user does by hand in a workspace, next to the agent. Its machine answers, and nothing is saved here.

mod workbench_browser;
mod workbench_files;
mod workbench_follow;
mod workbench_lines;
mod workbench_place;
mod workbench_processes;
mod workbench_send;
mod workbench_setup;
mod workbench_sign_in;
mod workbench_terminals;
mod workbench_update;

use huxflux_web::Web;
use utoipa_axum::router::OpenApiRouter;

pub use workbench_place::Place;

/// These need an `Extension` with the hub's `Live`.
pub fn routes() -> OpenApiRouter<Web> {
    workbench_browser::routes()
        .merge(workbench_files::routes())
        .merge(workbench_lines::routes())
        .merge(workbench_processes::routes())
        .merge(workbench_send::routes())
        .merge(workbench_setup::routes())
        .merge(workbench_sign_in::routes())
        .merge(workbench_terminals::routes())
        .merge(workbench_update::routes())
}
