use std::{collections::BTreeMap, path::Path};

/// What programs look for in every environment. The proxy is known by many names, and the folder for temporary files by
/// those that are given.
pub(crate) fn surroundings(
    home: &Path,
    (temporary, names): (&Path, &[String]),
    port: u16,
) -> BTreeMap<String, String> {
    let temporary = temporary.to_string_lossy().into_owned();
    let proxy = format!("http://127.0.0.1:{port}");
    let mut environment = BTreeMap::from([
        ("HOME".to_owned(), home.to_string_lossy().into_owned()),
        ("TMPDIR".into(), temporary.clone()),
        ("LANG".into(), "C.UTF-8".into()),
        ("SHELL".into(), "/bin/sh".into()),
        ("NODE_USE_ENV_PROXY".into(), "1".into()),
    ]);
    environment.extend(names.iter().map(|name| (name.clone(), temporary.clone())));
    for name in ["http_proxy", "https_proxy", "all_proxy"] {
        environment.insert(name.into(), proxy.clone());
        environment.insert(name.to_uppercase(), proxy.clone());
    }
    for name in ["no_proxy", "NO_PROXY"] {
        environment.insert(name.into(), "127.0.0.1,localhost,::1".into());
    }
    environment
}
