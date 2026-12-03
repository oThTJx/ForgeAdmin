//! Image CAPTCHA: short-lived, single-use challenges for the login form.
//!
//! Challenge codes live in a store (memory for tests, Postgres in product) so
//! multiple API instances validate the same challenge. `/auth/captcha` issues a
//! challenge; `/auth/login` consumes it exactly once.

use std::collections::HashMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex};

pub const CAPTCHA_TTL_SECS: u64 = 5 * 60;
const CODE_LEN: usize = 4;
const IMAGE_WIDTH: u32 = 160;
const IMAGE_HEIGHT: u32 = 60;
const CODE_ALPHABET: &[u8] = b"ABCDEFGHJKLMNPQRSTUVWXYZ23456789";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CaptchaChallenge {
    pub id: String,
    pub code: String,
    pub expires_at_unix: u64,
}

pub type CaptchaFuture<'a, T> = Pin<Box<dyn Future<Output = Result<T, String>> + Send + 'a>>;

pub trait CaptchaStore: Send + Sync {
    fn save<'a>(&'a self, challenge: CaptchaChallenge) -> CaptchaFuture<'a, ()>;
    /// Returns the code and deletes the challenge (single use); `None` when
    /// missing, expired, or already consumed.
    fn consume<'a>(&'a self, id: &'a str, now: u64) -> CaptchaFuture<'a, Option<String>>;
}

#[derive(Default)]
pub struct MemoryCaptchaStore {
    inner: Mutex<HashMap<String, (String, u64)>>,
}

impl MemoryCaptchaStore {
    pub fn new() -> Self {
        Self::default()
    }
}

impl CaptchaStore for MemoryCaptchaStore {
    fn save<'a>(&'a self, challenge: CaptchaChallenge) -> CaptchaFuture<'a, ()> {
        let now = challenge.expires_at_unix.saturating_sub(CAPTCHA_TTL_SECS);
        let mut map = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        map.retain(|_, (_, expires)| *expires >= now);
        map.insert(challenge.id, (challenge.code, challenge.expires_at_unix));
        Box::pin(async { Ok(()) })
    }

    fn consume<'a>(&'a self, id: &'a str, now: u64) -> CaptchaFuture<'a, Option<String>> {
        let mut map = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        match map.remove(id) {
            Some((code, expires)) if expires >= now => Box::pin(async move { Ok(Some(code)) }),
            _ => Box::pin(async { Ok(None) }),
        }
    }
}

/// Render a new challenge: returns the plaintext code and a base64 PNG.
///
/// Uses Apache-2.0/`MIT`-licensed crates (`image`, `rand`, `base64`) instead of
/// the unlicensed `captcha` crate that previously failed `cargo deny`.
pub fn new_challenge() -> Option<(String, String)> {
    use image::{ImageBuffer, ImageEncoder, Rgb};
    use rand::Rng;

    let mut rng = rand::thread_rng();
    let code: String = (0..CODE_LEN)
        .map(|_| {
            let idx = rng.gen_range(0..CODE_ALPHABET.len());
            CODE_ALPHABET[idx] as char
        })
        .collect();

    let mut img = ImageBuffer::from_pixel(IMAGE_WIDTH, IMAGE_HEIGHT, Rgb([245_u8, 247, 250]));
    // Light grid noise.
    for x in (0..IMAGE_WIDTH).step_by(10) {
        for y in 0..IMAGE_HEIGHT {
            let p = img.get_pixel_mut(x, y);
            p.0 = [210, 215, 220];
        }
    }
    for y in (0..IMAGE_HEIGHT).step_by(10) {
        for x in 0..IMAGE_WIDTH {
            let p = img.get_pixel_mut(x, y);
            p.0 = [210, 215, 220];
        }
    }
    for _ in 0..120 {
        let x = rng.gen_range(0..IMAGE_WIDTH);
        let y = rng.gen_range(0..IMAGE_HEIGHT);
        img.put_pixel(x, y, Rgb([rng.gen_range(160..220); 3]));
    }

    let ink = Rgb([30_u8, 40, 55]);
    let cell_w = IMAGE_WIDTH / CODE_LEN as u32;
    for (i, ch) in code.chars().enumerate() {
        let ox = i as u32 * cell_w + 12 + rng.gen_range(0..4);
        let oy = 12 + rng.gen_range(0..8);
        draw_glyph(&mut img, ch, ox, oy, ink);
    }

    let mut png = Vec::new();
    image::codecs::png::PngEncoder::new(&mut png)
        .write_image(
            img.as_raw(),
            IMAGE_WIDTH,
            IMAGE_HEIGHT,
            image::ColorType::Rgb8,
        )
        .ok()?;
    let image_base64 = base64::Engine::encode(&base64::engine::general_purpose::STANDARD, png);
    Some((code, image_base64))
}

/// Tiny 5×7 uppercase/digit glyphs (Forge-owned, no font files).
fn draw_glyph(
    img: &mut image::ImageBuffer<image::Rgb<u8>, Vec<u8>>,
    ch: char,
    ox: u32,
    oy: u32,
    color: image::Rgb<u8>,
) {
    let rows = glyph_rows(ch);
    for (row, bits) in rows.iter().enumerate() {
        for col in 0..5_u32 {
            if bits & (1 << (4 - col)) != 0 {
                let x = ox + col * 3;
                let y = oy + row as u32 * 3;
                for dx in 0..2_u32 {
                    for dy in 0..2_u32 {
                        if x + dx < IMAGE_WIDTH && y + dy < IMAGE_HEIGHT {
                            img.put_pixel(x + dx, y + dy, color);
                        }
                    }
                }
            }
        }
    }
}

fn glyph_rows(ch: char) -> [u8; 7] {
    // Packed 5-bit rows; subset sufficient for CAPTCHA_ALPHABET.
    match ch {
        'A' => [
            0b01110, 0b10001, 0b10001, 0b11111, 0b10001, 0b10001, 0b10001,
        ],
        'B' => [
            0b11110, 0b10001, 0b10001, 0b11110, 0b10001, 0b10001, 0b11110,
        ],
        'C' => [
            0b01110, 0b10001, 0b10000, 0b10000, 0b10000, 0b10001, 0b01110,
        ],
        'D' => [
            0b11110, 0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b11110,
        ],
        'E' => [
            0b11111, 0b10000, 0b10000, 0b11110, 0b10000, 0b10000, 0b11111,
        ],
        'F' => [
            0b11111, 0b10000, 0b10000, 0b11110, 0b10000, 0b10000, 0b10000,
        ],
        'G' => [
            0b01110, 0b10001, 0b10000, 0b10111, 0b10001, 0b10001, 0b01110,
        ],
        'H' => [
            0b10001, 0b10001, 0b10001, 0b11111, 0b10001, 0b10001, 0b10001,
        ],
        'J' => [
            0b00111, 0b00010, 0b00010, 0b00010, 0b00010, 0b10010, 0b01100,
        ],
        'K' => [
            0b10001, 0b10010, 0b10100, 0b11000, 0b10100, 0b10010, 0b10001,
        ],
        'L' => [
            0b10000, 0b10000, 0b10000, 0b10000, 0b10000, 0b10000, 0b11111,
        ],
        'M' => [
            0b10001, 0b11011, 0b10101, 0b10001, 0b10001, 0b10001, 0b10001,
        ],
        'N' => [
            0b10001, 0b11001, 0b10101, 0b10011, 0b10001, 0b10001, 0b10001,
        ],
        'P' => [
            0b11110, 0b10001, 0b10001, 0b11110, 0b10000, 0b10000, 0b10000,
        ],
        'Q' => [
            0b01110, 0b10001, 0b10001, 0b10001, 0b10101, 0b10010, 0b01101,
        ],
        'R' => [
            0b11110, 0b10001, 0b10001, 0b11110, 0b10100, 0b10010, 0b10001,
        ],
        'S' => [
            0b01111, 0b10000, 0b10000, 0b01110, 0b00001, 0b00001, 0b11110,
        ],
        'T' => [
            0b11111, 0b00100, 0b00100, 0b00100, 0b00100, 0b00100, 0b00100,
        ],
        'U' => [
            0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b01110,
        ],
        'V' => [
            0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b01010, 0b00100,
        ],
        'W' => [
            0b10001, 0b10001, 0b10001, 0b10001, 0b10101, 0b10101, 0b01010,
        ],
        'X' => [
            0b10001, 0b10001, 0b01010, 0b00100, 0b01010, 0b10001, 0b10001,
        ],
        'Y' => [
            0b10001, 0b10001, 0b01010, 0b00100, 0b00100, 0b00100, 0b00100,
        ],
        'Z' => [
            0b11111, 0b00001, 0b00010, 0b00100, 0b01000, 0b10000, 0b11111,
        ],
        '2' => [
            0b01110, 0b10001, 0b00001, 0b00010, 0b00100, 0b01000, 0b11111,
        ],
        '3' => [
            0b11110, 0b00001, 0b00001, 0b01110, 0b00001, 0b00001, 0b11110,
        ],
        '4' => [
            0b00010, 0b00110, 0b01010, 0b10010, 0b11111, 0b00010, 0b00010,
        ],
        '5' => [
            0b11111, 0b10000, 0b11110, 0b00001, 0b00001, 0b10001, 0b01110,
        ],
        '6' => [
            0b00110, 0b01000, 0b10000, 0b11110, 0b10001, 0b10001, 0b01110,
        ],
        '7' => [
            0b11111, 0b00001, 0b00010, 0b00100, 0b01000, 0b01000, 0b01000,
        ],
        '8' => [
            0b01110, 0b10001, 0b10001, 0b01110, 0b10001, 0b10001, 0b01110,
        ],
        '9' => [
            0b01110, 0b10001, 0b10001, 0b01111, 0b00001, 0b00010, 0b01100,
        ],
        _ => [
            0b01110, 0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b01110,
        ],
    }
}

/// DI singleton: the store plus whether login must present a captcha.
pub struct CaptchaSettings {
    pub store: Arc<dyn CaptchaStore>,
    pub required: bool,
}

impl CaptchaSettings {
    pub fn new(store: Arc<dyn CaptchaStore>, required: bool) -> Self {
        Self { store, required }
    }
}

#[cfg(feature = "redis")]
pub use redis_store::RedisCaptchaStore;

#[cfg(feature = "redis")]
mod redis_store {
    use super::{CaptchaChallenge, CaptchaFuture, CaptchaStore};
    use redis::aio::ConnectionManager;
    use redis::AsyncCommands;

    /// Challenges in Redis: `SET EX` on save, `GETDEL` on consume (single use).
    #[derive(Clone)]
    pub struct RedisCaptchaStore {
        conn: ConnectionManager,
        prefix: String,
    }

    impl RedisCaptchaStore {
        pub async fn connect(url: &str, prefix: impl Into<String>) -> Result<Self, String> {
            let client = redis::Client::open(url).map_err(|e| e.to_string())?;
            let conn = ConnectionManager::new(client)
                .await
                .map_err(|e| e.to_string())?;
            Ok(Self {
                conn,
                prefix: prefix.into(),
            })
        }

        fn key(&self, id: &str) -> String {
            format!("{}:captcha:{}", self.prefix, id)
        }
    }

    impl CaptchaStore for RedisCaptchaStore {
        fn save<'a>(&'a self, challenge: CaptchaChallenge) -> CaptchaFuture<'a, ()> {
            Box::pin(async move {
                let mut conn = self.conn.clone();
                let ttl = challenge.expires_at_unix.saturating_sub(unix_now()).max(1);
                let _: () = conn
                    .set_ex(self.key(&challenge.id), challenge.code, ttl)
                    .await
                    .map_err(|e| format!("redis: {e}"))?;
                Ok(())
            })
        }

        fn consume<'a>(&'a self, id: &'a str, _now: u64) -> CaptchaFuture<'a, Option<String>> {
            let key = self.key(id);
            Box::pin(async move {
                let mut conn = self.conn.clone();
                // TTL enforces expiry; GETDEL enforces single use.
                let code: Option<String> = redis::cmd("GETDEL")
                    .arg(&key)
                    .query_async(&mut conn)
                    .await
                    .map_err(|e| format!("redis: {e}"))?;
                Ok(code)
            })
        }
    }

    fn unix_now() -> u64 {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0)
    }
}

#[cfg(feature = "postgres")]
pub use pg::PgCaptchaStore;
#[cfg(feature = "postgres")]
pub use pg::SCHEMA_SQL as PG_CAPTCHA_SCHEMA_SQL;

#[cfg(feature = "postgres")]
mod pg {
    use super::{CaptchaChallenge, CaptchaFuture, CaptchaStore};
    use forge_data_postgres::PgDatabase;

    pub const SCHEMA_SQL: &str = r#"
CREATE TABLE IF NOT EXISTS forge_captchas (
    id TEXT PRIMARY KEY,
    code TEXT NOT NULL,
    expires_at BIGINT NOT NULL
);
CREATE INDEX IF NOT EXISTS forge_captchas_expires_idx ON forge_captchas(expires_at);
"#;

    pub struct PgCaptchaStore {
        db: PgDatabase,
    }

    impl PgCaptchaStore {
        pub fn new(db: PgDatabase) -> Self {
            Self { db }
        }
    }

    fn map_sqlx(e: sqlx::Error) -> String {
        format!("db: {e}")
    }

    impl CaptchaStore for PgCaptchaStore {
        fn save<'a>(&'a self, challenge: CaptchaChallenge) -> CaptchaFuture<'a, ()> {
            Box::pin(async move {
                sqlx::query(
                    "INSERT INTO forge_captchas (id, code, expires_at) VALUES ($1, $2, $3)
                     ON CONFLICT (id) DO UPDATE SET code = EXCLUDED.code, expires_at = EXCLUDED.expires_at",
                )
                .bind(&challenge.id)
                .bind(&challenge.code)
                .bind(challenge.expires_at_unix as i64)
                .execute(self.db.pool())
                .await
                .map_err(map_sqlx)?;
                // Opportunistic cleanup keeps the table bounded without a sweeper.
                let _ = sqlx::query("DELETE FROM forge_captchas WHERE expires_at < $1")
                    .bind(
                        challenge
                            .expires_at_unix
                            .saturating_sub(super::CAPTCHA_TTL_SECS) as i64,
                    )
                    .execute(self.db.pool())
                    .await;
                Ok(())
            })
        }

        fn consume<'a>(&'a self, id: &'a str, now: u64) -> CaptchaFuture<'a, Option<String>> {
            Box::pin(async move {
                let row: Option<(String, i64)> = sqlx::query_as(
                    "DELETE FROM forge_captchas WHERE id = $1 RETURNING code, expires_at",
                )
                .bind(id)
                .fetch_optional(self.db.pool())
                .await
                .map_err(map_sqlx)?;
                Ok(row.and_then(|(code, expires)| (expires as u64 >= now).then_some(code)))
            })
        }
    }
}

#[cfg(test)]
mod challenge_tests {
    use super::new_challenge;

    #[test]
    fn new_challenge_renders_png_base64() {
        let (code, b64) = new_challenge().expect("challenge");
        assert_eq!(code.len(), 4);
        assert!(!b64.is_empty());
        let bytes = base64::Engine::decode(&base64::engine::general_purpose::STANDARD, &b64)
            .expect("base64");
        assert!(bytes.starts_with(&[0x89, b'P', b'N', b'G']));
    }
}
