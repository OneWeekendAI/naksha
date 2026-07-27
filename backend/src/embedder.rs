use anyhow::{Context, Result};
use fastembed::{EmbeddingModel, InitOptions, TextEmbedding};
use std::sync::{Mutex, OnceLock};

// bge-small-en-v1.5: 384-dim, ~34MB, downloaded once into backend/data/fastembed_cache.
static MODEL: OnceLock<Mutex<TextEmbedding>> = OnceLock::new();

fn get_model() -> Result<&'static Mutex<TextEmbedding>> {
    if let Some(m) = MODEL.get() {
        return Ok(m);
    }
    // Baked into the image at build time in the container (NAKSHA_MODEL_CACHE), so a cold
    // job execution never pays the ~34MB download before its first embedding.
    let cache = std::env::var("NAKSHA_MODEL_CACHE")
        .unwrap_or_else(|_| concat!(env!("CARGO_MANIFEST_DIR"), "/data/fastembed_cache").to_string());
    let model = TextEmbedding::try_new(
        InitOptions::new(EmbeddingModel::BGESmallENV15)
            .with_cache_dir(cache.into())
            .with_show_download_progress(true),
    )
    .context("failed to init embedding model")?;
    let _ = MODEL.set(Mutex::new(model));
    Ok(MODEL.get().unwrap())
}

/// Blocking under the hood; runs on the blocking pool.
pub async fn embed(texts: Vec<String>) -> Result<Vec<Vec<f32>>> {
    tokio::task::spawn_blocking(move || {
        let model = get_model()?;
        let mut guard = model.lock().unwrap();
        guard.embed(texts, Some(64)).context("embedding failed")
    })
    .await?
}

pub fn to_blob(v: &[f32]) -> Vec<u8> {
    v.iter().flat_map(|f| f.to_le_bytes()).collect()
}

pub fn from_blob(b: &[u8]) -> Vec<f32> {
    b.chunks_exact(4).map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]])).collect()
}

pub fn cosine(a: &[f32], b: &[f32]) -> f32 {
    let (mut dot, mut na, mut nb) = (0.0f32, 0.0f32, 0.0f32);
    for (x, y) in a.iter().zip(b) {
        dot += x * y;
        na += x * x;
        nb += y * y;
    }
    if na == 0.0 || nb == 0.0 { 0.0 } else { dot / (na.sqrt() * nb.sqrt()) }
}
