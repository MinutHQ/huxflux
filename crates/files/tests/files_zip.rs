use axum::body::to_bytes;
use huxflux_files::{Files, ZipEntry};
use huxflux_kernel::FileHash;

use crate::support::{Hub, hub};

async fn saved(hub: &Hub, path: &str, content: &[u8]) -> ZipEntry {
    let hash = hub.upload(&hub.user, content).await;
    ZipEntry { path: path.into(), hash, size: content.len() as u64 }
}

async fn read(files: &Files, entries: Vec<ZipEntry>) -> Result<Vec<u8>, String> {
    let (body, length) = files.zip(entries).map_err(|error| error.code().to_owned())?;
    let content = to_bytes(body, usize::MAX).await.map_err(|error| error.to_string())?;
    assert_eq!(content.len() as u64, length);
    Ok(content.into())
}

/// Other programs have opened exactly these bytes. The checksum of these digits is the well-known example.
#[tokio::test]
async fn it_has_the_form_that_other_programs_open() {
    let hub = hub().await;
    let entries = vec![saved(&hub, "a/é.txt", b"123456789").await, saved(&hub, "b", b"1").await];
    let shared = "0a000008000000002100 2639f4cb 09000000 09000000 0800 0000";
    let small = "0a000008000000002100 b7efdc83 01000000 01000000 0100 0000";
    let expected = [
        &format!("504b0304 {shared} 612fc3a92e747874 313233343536373839"),
        &format!("504b0304 {small} 62 31"),
        &format!("504b0102 0a03 {shared} 000000000000 0000a481 00000000 612fc3a92e747874"),
        &format!("504b0102 0a03 {small} 000000000000 0000a481 2f000000 62"),
        "504b0506 00000000 0200 0200 65000000 4f000000 0000",
    ]
    .map(|part| part.replace(' ', ""))
    .concat();
    let found = read(&hub.files, entries).await.unwrap();
    let byte = |digits: &[u8]| u8::from_str_radix(std::str::from_utf8(digits).unwrap(), 16).unwrap();
    assert_eq!(found, expected.as_bytes().chunks(2).map(byte).collect::<Vec<_>>());
}

#[tokio::test]
async fn a_large_one_arrives_whole_and_a_broken_one_is_noticed() {
    let hub = hub().await;
    let content: Vec<u8> = (0..700_000_u32).map(|at| u8::try_from(at % 251).unwrap()).collect();
    let entry = saved(&hub, "large", &content).await;
    let found = read(&hub.files, vec![entry.clone()]).await.unwrap();
    assert_eq!(found[35..700_035], content);

    let missing = ZipEntry { hash: FileHash::of(b"missing"), ..entry.clone() };
    assert!(read(&hub.files, vec![entry.clone(), missing]).await.is_err());
    let other = ZipEntry { size: 5, ..entry.clone() };
    assert!(read(&hub.files, vec![other]).await.is_err());
    let huge = ZipEntry { size: 5 << 30, ..entry };
    assert_eq!(read(&hub.files, vec![huge]).await, Err("too_large".into()));
}
