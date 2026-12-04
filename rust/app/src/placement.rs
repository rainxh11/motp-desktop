use crate::{
    chrome::MIN_HEIGHT,
    vault::{Vault, atomic_write},
};
use anyhow::Result;
use gpui_kit::{Pixels, px};
use serde::{Deserialize, Serialize};
use std::{fs::File, io::Read};

#[derive(Deserialize, Serialize)]
struct Placement {
    height: f32,
}

pub(crate) fn restore_height(vault: &Vault) -> Option<Pixels> {
    let mut bytes = Vec::new();
    File::open(vault.window_placement_path())
        .ok()?
        .take(1025)
        .read_to_end(&mut bytes)
        .ok()?;
    if bytes.len() > 1024 {
        return None;
    }
    let Placement { height } = serde_json::from_slice(&bytes).ok()?;
    (height.is_finite() && height >= MIN_HEIGHT).then_some(px(height))
}

pub(crate) fn save_height(vault: &Vault, height: Pixels) -> Result<()> {
    let height = height.as_f32();
    if height.is_finite() && height >= MIN_HEIGHT {
        atomic_write(
            &vault.window_placement_path(),
            &serde_json::to_vec(&Placement { height })?,
        )?;
    }
    Ok(())
}
