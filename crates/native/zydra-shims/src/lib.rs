//! High-speed pure-Rust built-in Android native shims (`SQLite`, `Crypto`, `Zlib`, `Audio`).
//!
//! Lets common APKs bypass slow or fragile external NDK `.so` implementations for SQLite,
//! cryptography, zlib/gzip compression, and headless audio output.

pub mod audio;
pub mod crypto;
pub mod sqlite;
pub mod zlib;

pub use audio::{AudioConfig, AudioEncoding, AudioShim, AudioState, AudioTrack, AudioTrackStats};
pub use crypto::{CryptoShim, Mac, MessageDigest};
pub use sqlite::{SqlQueryResult, SqlValue, SqliteShim, SqliteTx};
pub use zlib::{CompressionFormat, ZlibShim};

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::{Path, PathBuf};
    use std::sync::Arc;
    use zydra_abi::VirtualFs;
    use zydra_types::{SnapshotInfo, ZydraError, ZydraResult};

    struct TestVfs {
        root: PathBuf,
    }

    impl TestVfs {
        fn new(label: &str) -> Self {
            let root = std::env::temp_dir().join(format!(
                "zydra_shims_test_{}_{}_{}",
                label,
                std::process::id(),
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap()
                    .as_nanos()
            ));
            std::fs::create_dir_all(&root).unwrap();
            Self { root }
        }
    }

    impl Drop for TestVfs {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.root);
        }
    }

    impl VirtualFs for TestVfs {
        fn resolve_android_path(&self, android_path: &str) -> ZydraResult<PathBuf> {
            Ok(self.root.join(android_path.trim_start_matches('/')))
        }
        fn read_file(&self, android_path: &str) -> ZydraResult<Vec<u8>> {
            Ok(std::fs::read(self.resolve_android_path(android_path)?)?)
        }
        fn write_file(&self, android_path: &str, data: &[u8]) -> ZydraResult<()> {
            let p = self.resolve_android_path(android_path)?;
            if let Some(parent) = p.parent() {
                std::fs::create_dir_all(parent)?;
            }
            std::fs::write(p, data)?;
            Ok(())
        }
        fn list_dir(&self, _android_path: &str) -> ZydraResult<Vec<String>> {
            Ok(vec![])
        }
        fn mkdir_all(&self, android_path: &str) -> ZydraResult<()> {
            std::fs::create_dir_all(self.resolve_android_path(android_path)?)?;
            Ok(())
        }
        fn remove(&self, android_path: &str) -> ZydraResult<()> {
            std::fs::remove_file(self.resolve_android_path(android_path)?)?;
            Ok(())
        }
        fn root_host_dir(&self) -> &Path {
            &self.root
        }
        fn snapshot_cow(&self, _snapshot_name: &str) -> ZydraResult<SnapshotInfo> {
            Err(ZydraError::Runtime("unused".into()))
        }
        fn restore_cow(&self, _snapshot_id: &str) -> ZydraResult<()> {
            Err(ZydraError::Runtime("unused".into()))
        }
        fn clone_rootfs_to(&self, _dest_dir: &Path) -> ZydraResult<bool> {
            Err(ZydraError::Runtime("unused".into()))
        }
    }

    #[test]
    fn sqlite_in_memory_crud_transactions_and_jailed_wal() {
        let db = SqliteShim::open_in_memory().expect("in-memory sqlite opens");
        assert!(db.is_in_memory());

        db.exec("CREATE TABLE kv (id INTEGER PRIMARY KEY AUTOINCREMENT, k TEXT UNIQUE, v INTEGER);")
            .unwrap();

        let inserted = db
            .execute(
                "INSERT INTO kv (k, v) VALUES (?1, ?2);",
                &[SqlValue::Text("alpha".into()), SqlValue::Integer(10)],
            )
            .unwrap();
        assert_eq!(inserted, 1);
        assert_eq!(db.last_insert_rowid(), 1);

        // Atomic transaction commit.
        db.with_transaction(|tx| {
            tx.execute(
                "INSERT INTO kv (k, v) VALUES (?1, ?2);",
                &[SqlValue::Text("beta".into()), SqlValue::Integer(20)],
            )?;
            tx.execute(
                "UPDATE kv SET v = ?1 WHERE k = ?2;",
                &[SqlValue::Integer(15), SqlValue::Text("alpha".into())],
            )?;
            Ok(())
        })
        .unwrap();

        // Atomic transaction rollback on error.
        let tx_err: ZydraResult<()> = db.with_transaction(|tx| {
            tx.execute(
                "INSERT INTO kv (k, v) VALUES (?1, ?2);",
                &[SqlValue::Text("gamma".into()), SqlValue::Integer(30)],
            )?;
            Err(ZydraError::Runtime("force rollback".into()))
        });
        assert!(tx_err.is_err());

        let res = db
            .query_rows("SELECT k, v FROM kv ORDER BY k ASC;", &[])
            .unwrap();
        assert_eq!(res.columns, vec!["k", "v"]);
        assert_eq!(
            res.rows,
            vec![
                vec![SqlValue::Text("alpha".into()), SqlValue::Integer(15)],
                vec![SqlValue::Text("beta".into()), SqlValue::Integer(20)],
            ]
        );

        // Jailed file-backed SQLite enables WAL mode and blocks path traversal.
        let vfs: Arc<dyn VirtualFs> = Arc::new(TestVfs::new("sqlite_wal"));
        let err = SqliteShim::open_jailed(&vfs, "/data/../../escape.db")
            .err()
            .expect("traversal must be blocked");
        assert!(matches!(err, ZydraError::Sandbox(_)));

        let jailed =
            SqliteShim::open_jailed(&vfs, "/data/data/com.example/databases/app.db").unwrap();
        assert_eq!(jailed.journal_mode().unwrap().to_ascii_lowercase(), "wal");
        jailed.exec("CREATE TABLE notes (body TEXT);").unwrap();
        jailed
            .execute(
                "INSERT INTO notes (body) VALUES (?1);",
                &[SqlValue::Text("jailed-ok".into())],
            )
            .unwrap();
        let q = jailed.query_rows("SELECT body FROM notes;", &[]).unwrap();
        assert_eq!(q.rows[0][0].as_str(), Some("jailed-ok"));
    }

    #[test]
    fn crypto_sha256_hmac_random_base64_and_hex_vectors() {
        // NIST FIPS 180-4 SHA-256 test vectors.
        assert_eq!(
            CryptoShim::sha256_hex(b""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        assert_eq!(
            CryptoShim::sha256_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );

        // Stateful MessageDigest matches one-shot SHA-256.
        let mut md = MessageDigest::from_algorithm("SHA-256").unwrap();
        md.update(b"ab");
        md.update(b"c");
        assert_eq!(
            CryptoShim::hex_encode(&md.digest()),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );

        // RFC 4231 Test Case 2: HMAC-SHA256("Jefe", "what do ya want for nothing?").
        let expected_hmac = "5bdcc146bf60754e6a042426089575c75a003f089d2739839dec58b964ec3843";
        assert_eq!(
            CryptoShim::hmac_sha256_hex(b"Jefe", b"what do ya want for nothing?"),
            expected_hmac
        );
        let expected_bytes = CryptoShim::hex_decode(expected_hmac).unwrap();
        assert!(CryptoShim::verify_hmac_sha256(
            b"Jefe",
            b"what do ya want for nothing?",
            &expected_bytes
        ));
        assert!(!CryptoShim::verify_hmac_sha256(
            b"WrongKey",
            b"what do ya want for nothing?",
            &expected_bytes
        ));

        // RFC 4648 Base64 & URL-safe Base64 roundtrip.
        assert_eq!(CryptoShim::base64_encode(b"foobar"), "Zm9vYmFy");
        assert_eq!(CryptoShim::base64_decode("Zm9vYmFy").unwrap(), b"foobar");
        let binary = [0xfb, 0xff, 0xbf, 0x00, 0x42];
        let url_enc = CryptoShim::base64_url_encode(&binary);
        assert!(!url_enc.contains('+'));
        assert!(!url_enc.contains('/'));
        assert!(!url_enc.contains('='));
        assert_eq!(CryptoShim::base64_url_decode(&url_enc).unwrap(), binary);

        // OS CSPRNG produces non-trivial random bytes.
        let r1 = CryptoShim::secure_random_bytes(32).unwrap();
        let r2 = CryptoShim::secure_random_bytes(32).unwrap();
        assert_eq!(r1.len(), 32);
        assert_ne!(r1, r2);
    }

    #[test]
    fn zlib_gzip_and_raw_deflate_roundtrip_plus_checksums() {
        let payload = b"Zydra pure-Rust zlib shim payload repeated! ".repeat(16);

        for fmt in [
            CompressionFormat::Zlib,
            CompressionFormat::Gzip,
            CompressionFormat::RawDeflate,
        ] {
            let compressed = ZlibShim::compress(fmt, &payload, 6).expect("compress succeeds");
            assert!(compressed.len() < payload.len());
            let restored = ZlibShim::decompress(fmt, &compressed).expect("decompress succeeds");
            assert_eq!(restored, payload);
        }

        // Standard IEEE CRC-32 ("123456789" -> 0xcbf43926) and Adler-32 ("Wikipedia" -> 0x11e60398).
        assert_eq!(ZlibShim::crc32(b"123456789"), 0xcbf4_3926);
        assert_eq!(ZlibShim::adler32(b"Wikipedia"), 0x11e6_0398);

        // Corrupt compressed data returns ZydraError::Format.
        let err = ZlibShim::zlib_decompress(b"not-valid-zlib").unwrap_err();
        assert!(matches!(err, ZydraError::Format(_)));
    }

    #[test]
    fn audio_shim_headless_state_buffering_and_underruns() {
        let audio = AudioShim::new();
        let cfg = AudioConfig {
            sample_rate: 48_000,
            channels: 2,
            encoding: AudioEncoding::Pcm16Bit,
            buffer_frames: 16,
        };
        let track = audio.create_track(cfg).expect("track created");
        assert_eq!(audio.active_track_count(), 1);
        assert_eq!(track.stats().state, AudioState::Stopped);

        // Write 8 stereo 16-bit frames (16 i16 samples = 32 bytes).
        let samples = vec![1000i16; 16];
        assert_eq!(track.write_pcm_i16(&samples).unwrap(), 32);
        assert_eq!(track.stats().buffered_frames, 8);
        assert_eq!(track.stats().total_frames_written, 8);

        // Draining while Stopped returns silence and does not count as an underrun.
        let silent = track.drain_frames(4);
        assert!(silent.iter().all(|&b| b == 0));
        assert_eq!(track.stats().underruns, 0);

        // Start playback: draining 4 frames succeeds cleanly; draining 8 frames triggers 1 underrun
        // (only 4 frames left) without blocking and zero-pads the tail.
        track.play();
        track.set_volume(0.8, 0.6);
        let first = track.drain_frames(4);
        assert_eq!(first.len(), 16);
        assert_ne!(first, vec![0u8; 16]);
        assert_eq!(track.stats().underruns, 0);
        assert_eq!(track.stats().buffered_frames, 4);

        let partial = track.drain_frames(8);
        assert_eq!(partial.len(), 32);
        assert_eq!(&partial[16..], &[0u8; 16]);
        assert_eq!(track.stats().underruns, 1);
        assert_eq!(track.stats().total_frames_consumed, 8);
        assert_eq!(audio.total_underruns(), 1);

        // Overflowing the bounded headless buffer drops oldest frames without blocking.
        let huge = vec![7i16; 40]; // 20 stereo frames > 16 capacity
        assert_eq!(track.write_pcm_i16(&huge).unwrap(), 80);
        assert_eq!(track.stats().buffered_frames, 16);
        assert_eq!(track.stats().dropped_frames, 4);

        track.pause();
        assert_eq!(track.stats().state, AudioState::Paused);
        assert!(audio.release_track(track.id()));
        assert_eq!(audio.active_track_count(), 0);
    }
}
