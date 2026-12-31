use crate::Problem;

const LONGEST: usize = 1024;

/// Whether this can be the path of a file in a package, also on another system.
pub fn check_path(path: &str) -> Result<(), Problem> {
    let is_name = |name: &str| !matches!(name, "" | "." | "..");
    let is_plain = |letter: char| !letter.is_control() && letter != '\\';
    let is_fine = path.len() <= LONGEST && path.split('/').all(is_name) && path.chars().all(is_plain);
    // On Windows, this would be a place on another disk.
    let has_drive = path.as_bytes().get(1) == Some(&b':');
    if is_fine && !has_drive { Ok(()) } else { Err(Problem::Path(path.chars().take(100).collect())) }
}
