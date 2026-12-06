//! Slider CAPTCHA: short-lived puzzle challenges for the login form.
//!
//! Flow (Geetest-style):
//! 1. `GET /auth/captcha` → background + piece; store keeps target X
//! 2. `POST /auth/captcha/verify` → check offset, issue one-time `PASS` ticket
//! 3. `POST /auth/login` → consume ticket (`code == PASS_MARK`)

use std::collections::HashMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex};

pub const CAPTCHA_TTL_SECS: u64 = 5 * 60;
/// One-time ticket written by `/auth/captcha/verify` and consumed at login.
pub const PASS_MARK: &str = "PASS";
/// Accepted drag error (px) around the target notch.
pub const SLIDER_TOLERANCE: i32 = 6;
const BG_WIDTH: u32 = 340;
const BG_HEIGHT: u32 = 180;
const PIECE_SIZE: u32 = 52;
const BUMP_R: i32 = 10;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CaptchaChallenge {
    pub id: String,
    /// Target slider X in pixels (decimal string).
    pub code: String,
    pub expires_at_unix: u64,
}

/// Public images for a slider challenge (answer stays server-side in `code`).
#[derive(Clone, Debug)]
pub struct SliderChallengeImages {
    pub answer_x: u32,
    pub background_base64: String,
    pub piece_base64: String,
    pub piece_y: u32,
    pub width: u32,
    pub height: u32,
    pub piece_size: u32,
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

/// Compare a submitted slider X against the stored answer (with tolerance).
pub fn verify_slider_code(expected: &str, submitted: &str) -> bool {
    let Some(exp) = expected.trim().parse::<i32>().ok() else {
        return false;
    };
    let Some(got) = submitted.trim().parse::<i32>().ok() else {
        return false;
    };
    (exp - got).abs() <= SLIDER_TOLERANCE
}

/// Render a puzzle-slider challenge (background + piece). Answer X is not public.
///
/// Uses Apache-2.0/`MIT`-licensed crates (`image`, `rand`, `base64`).
pub fn new_slider_challenge() -> Option<SliderChallengeImages> {
    use image::{ImageBuffer, Rgba};
    use rand::Rng;

    let mut rng = rand::thread_rng();
    let margin = PIECE_SIZE + BUMP_R as u32 + 12;
    let answer_x = rng.gen_range(margin..(BG_WIDTH - margin));
    let piece_y = rng.gen_range(18..(BG_HEIGHT - PIECE_SIZE - 18));

    let mut bg = paint_scene(&mut rng);
    let sample = bg.clone();
    let size = PIECE_SIZE as i32;

    // Soft outer shadow around the notch (expanded mask).
    for py in -3..size + 3 {
        for px in -3..size + 3 {
            let inside = jigsaw_mask(px, py, size, BUMP_R);
            let near = !inside
                && (jigsaw_mask(px - 1, py, size, BUMP_R)
                    || jigsaw_mask(px + 1, py, size, BUMP_R)
                    || jigsaw_mask(px, py - 1, size, BUMP_R)
                    || jigsaw_mask(px, py + 1, size, BUMP_R)
                    || jigsaw_mask(px - 2, py, size, BUMP_R)
                    || jigsaw_mask(px + 2, py, size, BUMP_R)
                    || jigsaw_mask(px, py - 2, size, BUMP_R)
                    || jigsaw_mask(px, py + 2, size, BUMP_R));
            if !near {
                continue;
            }
            let sx = answer_x as i32 + px;
            let sy = piece_y as i32 + py;
            if sx < 0 || sy < 0 || sx >= BG_WIDTH as i32 || sy >= BG_HEIGHT as i32 {
                continue;
            }
            let p = bg.get_pixel_mut(sx as u32, sy as u32);
            p.0[0] = (p.0[0] as u16 * 3 / 5) as u8;
            p.0[1] = (p.0[1] as u16 * 3 / 5) as u8;
            p.0[2] = (p.0[2] as u16 * 3 / 5) as u8;
        }
    }

    let mut piece = ImageBuffer::from_pixel(PIECE_SIZE, PIECE_SIZE, Rgba([0, 0, 0, 0]));
    for py in 0..size {
        for px in 0..size {
            if !jigsaw_mask(px, py, size, BUMP_R) {
                continue;
            }
            let sx = answer_x as i32 + px;
            let sy = piece_y as i32 + py;
            if sx < 0 || sy < 0 || sx >= BG_WIDTH as i32 || sy >= BG_HEIGHT as i32 {
                continue;
            }
            let src = *sample.get_pixel(sx as u32, sy as u32);
            let edge = jigsaw_edge(px, py, size, BUMP_R);
            // White rim on the movable piece (classic slider look).
            let pix = if edge {
                Rgba([
                    ((src.0[0] as u16 + 255) / 2) as u8,
                    ((src.0[1] as u16 + 255) / 2) as u8,
                    ((src.0[2] as u16 + 255) / 2) as u8,
                    255,
                ])
            } else {
                src
            };
            piece.put_pixel(px as u32, py as u32, pix);

            // Notch: deep tint + crisp rim.
            let hole = if edge {
                Rgba([255, 255, 255, 255])
            } else {
                Rgba([
                    (src.0[0] as u16 * 45 / 100) as u8,
                    (src.0[1] as u16 * 45 / 100) as u8,
                    (src.0[2] as u16 * 50 / 100) as u8,
                    255,
                ])
            };
            bg.put_pixel(sx as u32, sy as u32, hole);
        }
    }

    Some(SliderChallengeImages {
        answer_x,
        background_base64: encode_png(&bg, BG_WIDTH, BG_HEIGHT)?,
        piece_base64: encode_png(&piece, PIECE_SIZE, PIECE_SIZE)?,
        piece_y,
        width: BG_WIDTH,
        height: BG_HEIGHT,
        piece_size: PIECE_SIZE,
    })
}

fn paint_scene(rng: &mut impl rand::Rng) -> image::ImageBuffer<image::Rgba<u8>, Vec<u8>> {
    use image::{ImageBuffer, Rgba};

    // Sky → distant haze → ground (reads more like stock slider photos).
    let mut bg = ImageBuffer::from_fn(BG_WIDTH, BG_HEIGHT, |x, y| {
        let yy = y as f32 / BG_HEIGHT as f32;
        let xx = x as f32 / BG_WIDTH as f32;
        if yy < 0.55 {
            let t = yy / 0.55;
            Rgba([
                (120.0 + 60.0 * xx + 40.0 * t) as u8,
                (170.0 + 30.0 * (1.0 - xx) + 25.0 * t) as u8,
                (220.0 - 30.0 * t) as u8,
                255,
            ])
        } else {
            let t = (yy - 0.55) / 0.45;
            Rgba([
                (70.0 + 50.0 * t + 20.0 * xx) as u8,
                (130.0 + 40.0 * t) as u8,
                (75.0 + 20.0 * t) as u8,
                255,
            ])
        }
    });

    // Sun.
    let sun_x = rng.gen_range(40..BG_WIDTH - 40) as i32;
    let sun_y = rng.gen_range(18..55);
    fill_circle(&mut bg, sun_x, sun_y, 16, Rgba([255, 236, 170, 255]));
    fill_circle(&mut bg, sun_x, sun_y, 22, Rgba([255, 245, 200, 55]));

    // Hills.
    for i in 0..3 {
        let base_y = (BG_HEIGHT as i32 * 11 / 20) + i * 14;
        let amp = 18 + i * 6;
        let phase = rng.gen_range(0.0..std::f32::consts::TAU);
        for x in 0..BG_WIDTH as i32 {
            let wave = ((x as f32 * 0.02 + phase).sin() * amp as f32
                + (x as f32 * 0.011).cos() * 8.0) as i32;
            let y0 = (base_y + wave).clamp(0, BG_HEIGHT as i32 - 1);
            let shade = (95 + i * 22).min(160) as u8;
            for y in y0..BG_HEIGHT as i32 {
                let p = bg.get_pixel_mut(x as u32, y as u32);
                p.0[0] = ((p.0[0] as u16 + shade as u16) / 2) as u8;
                p.0[1] = ((p.0[1] as u16 + (shade as u16 + 30)) / 2) as u8;
                p.0[2] = ((p.0[2] as u16 + (shade as u16 / 2)) / 2) as u8;
            }
        }
    }

    // Tree dots / foliage.
    for _ in 0..28 {
        let x = rng.gen_range(8..BG_WIDTH - 8) as i32;
        let y = rng.gen_range((BG_HEIGHT * 9 / 20)..(BG_HEIGHT - 12)) as i32;
        let r = rng.gen_range(4..11);
        let g = rng.gen_range(90..150) as u8;
        fill_circle(&mut bg, x, y, r, Rgba([40, g, 55, 210]));
    }

    // Clouds.
    for _ in 0..4 {
        let cx = rng.gen_range(30..BG_WIDTH - 30) as i32;
        let cy = rng.gen_range(16..70);
        for _ in 0..5 {
            let dx = rng.gen_range(-18..18);
            let dy = rng.gen_range(-6..6);
            fill_circle(
                &mut bg,
                cx + dx,
                cy + dy,
                rng.gen_range(8..16),
                Rgba([255, 255, 255, 70]),
            );
        }
    }

    // Film grain.
    for _ in 0..900 {
        let x = rng.gen_range(0..BG_WIDTH);
        let y = rng.gen_range(0..BG_HEIGHT);
        let p = bg.get_pixel_mut(x, y);
        let d = rng.gen_range(0..18) as u8;
        if rng.gen_bool(0.5) {
            p.0[0] = p.0[0].saturating_add(d);
            p.0[1] = p.0[1].saturating_add(d);
            p.0[2] = p.0[2].saturating_add(d);
        } else {
            p.0[0] = p.0[0].saturating_sub(d);
            p.0[1] = p.0[1].saturating_sub(d);
            p.0[2] = p.0[2].saturating_sub(d);
        }
    }
    bg
}

/// Backward-compatible helper used by older tests: returns `(code, background_png)`.
pub fn new_challenge() -> Option<(String, String)> {
    let c = new_slider_challenge()?;
    Some((c.answer_x.to_string(), c.background_base64))
}

fn encode_png(
    img: &image::ImageBuffer<image::Rgba<u8>, Vec<u8>>,
    w: u32,
    h: u32,
) -> Option<String> {
    use image::ImageEncoder;
    let mut png = Vec::new();
    image::codecs::png::PngEncoder::new(&mut png)
        .write_image(img.as_raw(), w, h, image::ColorType::Rgba8)
        .ok()?;
    Some(base64::Engine::encode(
        &base64::engine::general_purpose::STANDARD,
        png,
    ))
}

fn fill_circle(
    img: &mut image::ImageBuffer<image::Rgba<u8>, Vec<u8>>,
    cx: i32,
    cy: i32,
    r: i32,
    color: image::Rgba<u8>,
) {
    let (w, h) = (img.width() as i32, img.height() as i32);
    let r2 = r * r;
    let a = color.0[3] as u16;
    for y in (cy - r).max(0)..(cy + r + 1).min(h) {
        for x in (cx - r).max(0)..(cx + r + 1).min(w) {
            let dx = x - cx;
            let dy = y - cy;
            if dx * dx + dy * dy > r2 {
                continue;
            }
            let p = img.get_pixel_mut(x as u32, y as u32);
            for i in 0..3 {
                p.0[i] = (((255 - a) * p.0[i] as u16 + a * color.0[i] as u16) / 255) as u8;
            }
        }
    }
}

/// Classic jigsaw: square body + right bump − top hole.
fn jigsaw_mask(x: i32, y: i32, size: i32, r: i32) -> bool {
    let body = r;
    let in_body = x >= 0 && x < size - r && y >= body && y < size;
    let bump_cx = size - r;
    let bump_cy = size / 2;
    let in_bump = (x - bump_cx) * (x - bump_cx) + (y - bump_cy) * (y - bump_cy) <= r * r;
    let hole_cx = size / 2;
    let hole_cy = body;
    let in_hole = (x - hole_cx) * (x - hole_cx) + (y - hole_cy) * (y - hole_cy) < r * r;
    (in_body || in_bump) && !in_hole
}

fn jigsaw_edge(x: i32, y: i32, size: i32, r: i32) -> bool {
    jigsaw_mask(x, y, size, r)
        && !(jigsaw_mask(x - 1, y, size, r)
            && jigsaw_mask(x + 1, y, size, r)
            && jigsaw_mask(x, y - 1, size, r)
            && jigsaw_mask(x, y + 1, size, r))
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
    use super::{new_slider_challenge, verify_slider_code};

    #[test]
    fn slider_challenge_renders_png_pair() {
        let c = new_slider_challenge().expect("challenge");
        assert!(c.answer_x > 0);
        assert!(!c.background_base64.is_empty());
        assert!(!c.piece_base64.is_empty());
        let bytes = base64::Engine::decode(
            &base64::engine::general_purpose::STANDARD,
            &c.background_base64,
        )
        .expect("base64");
        assert!(bytes.starts_with(&[0x89, b'P', b'N', b'G']));
        assert!(verify_slider_code(
            &c.answer_x.to_string(),
            &c.answer_x.to_string()
        ));
        assert!(verify_slider_code(
            &c.answer_x.to_string(),
            &(c.answer_x as i32 + 3).to_string()
        ));
        assert!(!verify_slider_code(
            &c.answer_x.to_string(),
            &(c.answer_x as i32 + 20).to_string()
        ));
    }
}
