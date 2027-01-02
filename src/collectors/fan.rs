use crate::collectors::game_curve_pct;
use crate::collectors::smc::SmcConnection;
use crate::state::{FanControlMode, FanInfo, FanMetrics};

pub fn sample_fans(smc: Option<&SmcConnection>) -> FanMetrics {
    let mut fans = Vec::new();
    let Some(smc) = smc else {
        return FanMetrics { fans };
    };

    let num_fans = smc.read_key_f32("FNum").unwrap_or(0.0).round() as usize;
    let count = num_fans.min(4);
    for idx in 0..count {
        let ac_key = format!("F{}Ac", idx);
        let mn_key = format!("F{}Mn", idx);
        let mx_key = format!("F{}Mx", idx);
        let tg_key = format!("F{}Tg", idx);
        let md_lo = format!("F{}md", idx);
        let md_hi = format!("F{}Md", idx);
        if let Some(rpm) = smc.read_key_f32(&ac_key) {
            if rpm >= 0.0 && rpm < 20_000.0 {
                let min_rpm = smc
                    .read_key_f32(&mn_key)
                    .filter(|&v| v >= 0.0 && v < 20_000.0);
                let max_rpm = smc
                    .read_key_f32(&mx_key)
                    .filter(|&v| v > 100.0 && v < 20_000.0);
                let target_rpm = smc
                    .read_key_f32(&tg_key)
                    .filter(|&v| v >= 0.0 && v < 20_000.0);
                let dc_key = format!("F{}Dc", idx);
                let duty_pct = smc
                    .read_key_f32(&dc_key)
                    .filter(|&v| v.is_finite() && (0.0..=1.0).contains(&v))
                    .map(|v| v * 100.0);
                let (power_watts, power_is_estimated) =
                    read_or_estimate_fan_power(smc, idx, rpm, max_rpm, duty_pct);
                let manual_mode = smc
                    .read_key_f32(&md_lo)
                    .or_else(|| smc.read_key_f32(&md_hi))
                    .map(|v| v >= 0.5)
                    .or_else(|| {
                        smc.read_key_f32("FS! ")
                            .map(|v| ((v as u32) & (1u32 << idx)) != 0)
                    })
                    .or_else(|| smc.read_key_f32("Ftst").map(|v| v >= 0.5))
                    .unwrap_or(false);
                fans.push(FanInfo {
                    index: idx,
                    rpm,
                    min_rpm,
                    max_rpm,
                    target_rpm,
                    duty_pct,
                    power_watts,
                    power_is_estimated,
                    manual_mode,
                });
            }
        }
    }
    FanMetrics { fans }
}

/// Read dedicated fan power sensor from AppleSMC when available (Intel / select Macs),
/// otherwise estimate honestly using real `F*Dc` PWM duty cycle + blower RPM cube law.
fn read_or_estimate_fan_power(
    smc: &SmcConnection,
    idx: usize,
    rpm: f32,
    max_rpm: Option<f32>,
    duty_pct: Option<f32>,
) -> (Option<f32>, bool) {
    // 1. Direct hardware wattage rail keys
    let key_candidates = [
        format!("PF{}R", idx),
        format!("PF{}r", idx),
        format!("P{}FN", idx),
        "PFan".to_string(),
        "PFAR".to_string(),
    ];
    for k in &key_candidates {
        if let Some(w) = smc.read_key_f32(k) {
            if (0.01..=30.0).contains(&w) {
                return (Some(w), false);
            }
        }
    }
    // 2. Hardware voltage * current rail (VF*R * IF*R)
    let v_key = format!("VF{}R", idx);
    let i_key = format!("IF{}R", idx);
    if let (Some(v), Some(i)) = (smc.read_key_f32(&v_key), smc.read_key_f32(&i_key)) {
        let w = v * i;
        if (0.01..=30.0).contains(&w) {
            return (Some(w), false);
        }
    }
    // 3. Honest physics estimate (flagged `power_is_estimated = true` so UI displays `~`)
    if rpm <= 10.0 {
        return (Some(0.0), true);
    }
    let max_r = max_rpm.unwrap_or(5000.0).max(1000.0);
    let ratio = (rpm / max_r).clamp(0.0, 1.0);
    let rpm_cube = ratio * ratio * ratio;
    // Typical Apple blower fan: ~0.04W controller idle + ~2.8W full-speed mechanical/motor load.
    let load_factor = match duty_pct {
        Some(dc) => {
            let d = (dc / 100.0).clamp(0.0, 1.0);
            0.5 * d + 0.5 * rpm_cube
        }
        None => rpm_cube,
    };
    let est_w = (0.04 + 2.8 * load_factor).clamp(0.04, 5.0);
    (Some(est_w), true)
}

/// Apply the requested fan control mode to all detected macOS fans via AppleSMC.
/// Automatically forces 100% cooling if silicon temperature exceeds 92°C for hardware safety.
pub fn apply_fan_control(
    smc: Option<&SmcConnection>,
    fans: &[FanInfo],
    mode: FanControlMode,
    max_temp_c: Option<f32>,
    target_pct_override: Option<u8>,
) -> Result<String, String> {
    let smc = smc.ok_or_else(|| "AppleSMC not available on this Mac".to_string())?;
    if fans.is_empty() {
        return Err("No physical fan detected (fanless Mac)".to_string());
    }

    if matches!(mode, FanControlMode::Auto) {
        restore_fans_auto(Some(smc), fans.len());
        return Ok("Restored system Auto fan control".to_string());
    }

    // Hardware thermal safety override: force 100% if >= 92°C
    let thermal_override = max_temp_c.map(|t| t >= 92.0).unwrap_or(false);
    let target_pct = if thermal_override {
        100u8
    } else if let Some(ov) = target_pct_override {
        ov.clamp(20, 100)
    } else {
        match mode {
            FanControlMode::Auto => 0,
            FanControlMode::Game => game_curve_pct(max_temp_c, None),
            FanControlMode::Boost => 70,
            FanControlMode::Manual(p) => p.clamp(20, 100),
        }
    };

    // 1. Apple Silicon thermal unlock key (`Ftst = 1`), if present on this Mac
    if smc.key_info("Ftst").is_some() {
        let _ = smc.write_key_f32("Ftst", 1.0);
    }

    // 2. Classic `FS! ` forced-fan bitmask (Intel & select Apple Silicon models), if present
    let has_fs_mask = smc.key_info("FS! ").is_some();
    if has_fs_mask {
        let mut mask: u16 = 0;
        for fan in fans {
            if fan.index < 16 {
                mask |= 1u16 << fan.index;
            }
        }
        let _ = smc.write_key_f32("FS! ", mask as f32);
    }

    let mut applied_rpm = 0.0f32;
    for fan in fans {
        let min_r = fan.min_rpm.unwrap_or(1000.0).max(800.0);
        let max_r = fan.max_rpm.unwrap_or(5500.0).max(min_r + 500.0);
        // Scale against max_rpm so requested % matches displayed (rpm / max_rpm) 1:1
        let target_rpm = (max_r * (target_pct as f32 / 100.0)).clamp(min_r, max_r);
        let md_lo = format!("F{}md", fan.index);
        let md_hi = format!("F{}Md", fan.index);
        let tg_key = format!("F{}Tg", fan.index);
        // Apple Silicon uses lowercase `F0md` (`ui8 `: 1 = Forced, 0 = Auto); older Macs may use `F0Md`
        if smc.key_info(&md_lo).is_some() {
            smc.write_key_f32(&md_lo, 1.0)?;
        } else if smc.key_info(&md_hi).is_some() {
            smc.write_key_f32(&md_hi, 1.0)?;
        }
        // Write target RPM (`F0Tg`)
        smc.write_key_f32(&tg_key, target_rpm)?;
        applied_rpm = target_rpm;
    }

    if thermal_override {
        Ok(format!(
            "Thermal safety >=92°C -> forced 100% (~{:.0} RPM)",
            applied_rpm
        ))
    } else {
        Ok(format!(
            "{} -> {}% (~{:.0} RPM)",
            mode.label(false),
            target_pct,
            applied_rpm
        ))
    }
}

/// Always restore fans to system automatic control (`F*Md = 0`, `FS!  = 0`, `Ftst = 0`) on exit or Auto mode.
pub fn restore_fans_auto(smc: Option<&SmcConnection>, fan_count: usize) {
    let Some(smc) = smc else {
        return;
    };
    for idx in 0..fan_count.min(4) {
        let md_lo = format!("F{}md", idx);
        let md_hi = format!("F{}Md", idx);
        if smc.key_info(&md_lo).is_some() {
            let _ = smc.write_key_f32(&md_lo, 0.0);
        }
        if smc.key_info(&md_hi).is_some() {
            let _ = smc.write_key_f32(&md_hi, 0.0);
        }
    }
    if smc.key_info("FS! ").is_some() {
        let _ = smc.write_key_f32("FS! ", 0.0);
    }
    if smc.key_info("Ftst").is_some() {
        let _ = smc.write_key_f32("Ftst", 0.0);
    }
}
