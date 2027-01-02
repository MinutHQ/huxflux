use huxflux_kernel::{ProjectId, RepositoryId, Result};
use huxflux_store::Tx;

use crate::{workspaces_lines_store, workspaces_merges::check_line};

/// Where the finished work of a project comes together. It keeps the first name it got.
pub fn set_project_line(
    tx: &mut Tx<'_>,
    project: ProjectId,
    repository: RepositoryId,
    line: &str,
) -> Result<()> {
    workspaces_lines_store::add_line(tx.connection(), project, repository, &check_line(line)?)
}
