//! In-process recovery rehearsal for disposable stopped clusters. The archive
//! is an anonymous temporary file and the unique key exists only in this test.
//! The nonce authenticates record order. A final empty record authenticates EOF.
use aes_gcm::{Aes256Gcm, KeyInit, aead::AeadInPlace};
use std::{
    fs::{DirBuilder, File},
    io::{Read, Seek, Write},
    os::unix::fs::DirBuilderExt,
    path::Path,
    process::{Command, Stdio},
};

const RECORD: usize = 1024 * 1024;
const TAG: usize = 16;
const CONTEXT: &[u8] = b"pages/stopped-cluster-fixture/v1";

pub struct Backup {
    encrypted: File,
    cipher: Aes256Gcm,
}

fn nonce(counter: u64) -> [u8; 12] {
    let mut bytes = [0; 12];
    bytes[4..].copy_from_slice(&counter.to_be_bytes());
    bytes
}

pub fn capture(directory: &Path) -> Backup {
    assert!(directory.join("PG_VERSION").is_file());
    assert!(
        !directory.join("postmaster.pid").exists(),
        "Stop PostgreSQL first"
    );
    let mut tar = Command::new("tar")
        .current_dir(directory)
        .env_remove("TAR_OPTIONS")
        .args(["-cf", "-", "."])
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut input = tar.stdout.take().unwrap();
    let cipher = Aes256Gcm::new(&rand::random::<[u8; 32]>().into());
    let mut encrypted = tempfile::tempfile().unwrap();
    let mut data = Vec::with_capacity(RECORD + TAG);
    for index in 0u64.. {
        data.clear();
        input
            .by_ref()
            .take(RECORD as u64)
            .read_to_end(&mut data)
            .unwrap();
        let last = data.is_empty();
        cipher
            .encrypt_in_place(&nonce(index).into(), CONTEXT, &mut data)
            .unwrap();
        encrypted
            .write_all(&(data.len() as u32).to_be_bytes())
            .unwrap();
        encrypted.write_all(&data).unwrap();
        if last {
            break;
        }
    }
    assert!(tar.wait().unwrap().success());
    encrypted.sync_all().unwrap();
    Backup { encrypted, cipher }
}

impl Backup {
    #[allow(dead_code)]
    pub fn bytes(&self) -> u64 {
        self.encrypted.metadata().unwrap().len()
    }

    pub fn restore(&self, destination: &Path) {
        DirBuilder::new().mode(0o700).create(destination).unwrap();
        let mut input = &self.encrypted;
        input.rewind().unwrap();
        let mut tar = Command::new("tar")
            .current_dir(destination)
            .env_remove("TAR_OPTIONS")
            .args(["-xf", "-"])
            .stdin(Stdio::piped())
            .spawn()
            .unwrap();
        let mut output = tar.stdin.take().unwrap();
        let mut data = Vec::with_capacity(RECORD + TAG);
        for index in 0u64.. {
            let mut len = [0; 4];
            input.read_exact(&mut len).unwrap();
            let count = u32::from_be_bytes(len) as usize;
            assert!((TAG..=RECORD + TAG).contains(&count));
            data.resize(count, 0);
            input.read_exact(&mut data).unwrap();
            self.cipher
                .decrypt_in_place(&nonce(index).into(), CONTEXT, &mut data)
                .unwrap();
            if data.is_empty() {
                break;
            }
            output.write_all(&data).unwrap();
        }
        assert_eq!(input.read(&mut [0]).unwrap(), 0);
        drop(output);
        assert!(tar.wait().unwrap().success());
        assert!(destination.join("PG_VERSION").is_file());
    }
}
