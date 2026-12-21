//! Applies the motherboard LED settings through the Aura USB controller.

use crate::config::{parse_hex_color, BoardLedCfg};
use crate::device::aura_usb::{AuraUsb, MAINBOARD_CHANNEL};
use crate::device::hid::open_aura;
use crate::device::HidTransport;
use crate::{info, warn};
use anyhow::Result;

fn scaled(hex: &str, brightness: f32, off: bool) -> Result<(u8, u8, u8)> {
    if off {
        return Ok((0, 0, 0));
    }
    let (r, g, b) = parse_hex_color(hex)?;
    let k = brightness.clamp(0.0, 1.0);
    let f = |v: u8| (v as f32 * k).round() as u8;
    Ok((f(r), f(g), f(b)))
}

type ChannelColors = Vec<(u8, Vec<(u8, u8, u8)>)>;

/// Colours per channel for a configuration: (channel, LED colours).
pub fn plan(cfg: &BoardLedCfg, mainboard_leds: usize) -> Result<ChannelColors> {
    let rgb = scaled(&cfg.rgb_color, cfg.brightness, cfg.off)?;
    let argb = scaled(&cfg.argb_color, cfg.brightness, cfg.off)?;
    let mut v = vec![(MAINBOARD_CHANNEL, vec![rgb; mainboard_leds.max(1)])];
    for h in 0..cfg.argb_headers.clamp(1, 3) {
        v.push((h, vec![argb; cfg.argb_leds.clamp(1, 120) as usize]));
    }
    Ok(v)
}

pub fn apply_with<T: HidTransport>(dev: &mut AuraUsb<T>, cfg: &BoardLedCfg, mainboard_leds: usize) -> Result<()> {
    for (ch, colors) in plan(cfg, mainboard_leds)? {
        dev.set_direct(ch, &colors)?;
    }
    Ok(())
}

/// Open the controller, log what it reports and apply `cfg`.
pub fn apply(cfg: &BoardLedCfg) -> Result<()> {
    let mut dev = AuraUsb::new(open_aura()?);
    match dev.identify() {
        Ok((name, table)) => {
            let hex: Vec<String> = table.iter().take(64).map(|b| format!("{b:02X}")).collect();
            info!("Aura controller: {name}; config table: {}", hex.join(" "));
        }
        Err(e) => warn!("Aura controller did not answer the identify request: {e:#}"),
    }
    apply_with(&mut dev, cfg, 3)?;
    info!(
        "motherboard LEDs: {} (rgb {}, argb {} x{} on {} header(s), {:.0}%)",
        if cfg.off { "off" } else { "on" },
        cfg.rgb_color,
        cfg.argb_color,
        cfg.argb_leds,
        cfg.argb_headers,
        cfg.brightness * 100.0
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plan_scales_and_offs() {
        let mut c = BoardLedCfg { brightness: 0.5, ..Default::default() };
        let p = plan(&c, 3).unwrap();
        assert_eq!(p[0].0, MAINBOARD_CHANNEL);
        assert_eq!(p[0].1[0], (128, 40, 0));
        assert_eq!(p[1].0, 0);
        assert_eq!(p[1].1.len(), 30);
        c.off = true;
        assert!(plan(&c, 3).unwrap().iter().all(|(_, v)| v.iter().all(|x| *x == (0, 0, 0))));
    }
}
