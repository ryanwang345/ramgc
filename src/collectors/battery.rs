use crate::collectors::iokit::{
    cf_dict_get_bool, cf_dict_get_i64, cf_dict_get_subdict, for_each_service_properties,
};
use crate::state::BatteryMetrics;

pub fn sample_battery() -> Option<BatteryMetrics> {
    let mut result: Option<BatteryMetrics> = None;

    for_each_service_properties("AppleSmartBattery", |dict| {
        if result.is_some() {
            return;
        }
        // Must have a battery installed
        if cf_dict_get_bool(dict, "BatteryInstalled") == Some(false) {
            return;
        }

        let cur = cf_dict_get_i64(dict, "CurrentCapacity");
        let max = cf_dict_get_i64(dict, "MaxCapacity");
        let raw_cur = cf_dict_get_i64(dict, "AppleRawCurrentCapacity");
        let raw_max = cf_dict_get_i64(dict, "AppleRawMaxCapacity");
        let design = cf_dict_get_i64(dict, "DesignCapacity");

        let charge_pct = match (cur, max) {
            (Some(c), Some(m)) if m > 0 => ((c as f64 / m as f64) * 100.0).clamp(0.0, 100.0) as f32,
            _ => match (raw_cur, raw_max) {
                (Some(c), Some(m)) if m > 0 => {
                    ((c as f64 / m as f64) * 100.0).clamp(0.0, 100.0) as f32
                }
                _ => return,
            },
        };

        let health_pct = match (raw_max.or(max), design) {
            (Some(rm), Some(d)) if d > 0 => {
                let pct = (rm as f64 / d as f64) * 100.0;
                if (10.0..=120.0).contains(&pct) {
                    Some(pct.min(100.0) as f32)
                } else {
                    None
                }
            }
            _ => None,
        };

        let is_charging = cf_dict_get_bool(dict, "IsCharging").unwrap_or(false);
        let external_connected = cf_dict_get_bool(dict, "ExternalConnected").unwrap_or(false);
        let fully_charged = cf_dict_get_bool(dict, "FullyCharged").unwrap_or(false);
        let cycle_count = cf_dict_get_i64(dict, "CycleCount")
            .filter(|&v| v >= 0 && v < 100_000)
            .map(|v| v as u32);

        // macOS AppleSmartBattery reports Temperature in centi-Celsius (e.g. 2950 -> 29.5°C)
        let temp_c = cf_dict_get_i64(dict, "Temperature").and_then(|raw| {
            let c = raw as f32 / 100.0;
            if (5.0..=90.0).contains(&c) {
                Some(c)
            } else {
                None
            }
        });

        let time_remaining_mins = cf_dict_get_i64(dict, "TimeRemaining")
            .filter(|&m| m > 0 && m < 6000)
            .or_else(|| {
                if is_charging {
                    cf_dict_get_i64(dict, "AvgTimeToFull").filter(|&m| m > 0 && m < 6000)
                } else {
                    cf_dict_get_i64(dict, "AvgTimeToEmpty").filter(|&m| m > 0 && m < 6000)
                }
            })
            .map(|m| m as u32);

        // Apple Silicon provides accurate whole-system load in mW inside PowerTelemetryData
        let mut system_load_w: Option<f32> = None;
        let mut adapter_w: Option<f32> = None;
        if let Some(telemetry) = cf_dict_get_subdict(dict, "PowerTelemetryData") {
            if let Some(mw) = cf_dict_get_i64(&telemetry, "SystemLoad") {
                if mw > 0 && mw < 300_000 {
                    system_load_w = Some(mw as f32 / 1000.0);
                }
            }
            if let Some(mw) = cf_dict_get_i64(&telemetry, "SystemPowerIn") {
                if mw > 0 && mw < 300_000 {
                    adapter_w = Some(mw as f32 / 1000.0);
                }
            }
        }

        // Fallback to direct battery Voltage (mV) * InstantAmperage (mA)
        let batt_w = match (
            cf_dict_get_i64(dict, "Voltage"),
            cf_dict_get_i64(dict, "InstantAmperage").or_else(|| cf_dict_get_i64(dict, "Amperage")),
        ) {
            (Some(mv), Some(ma)) if mv > 0 => {
                let watts = (mv as f64 * (ma as f64).abs()) / 1_000_000.0;
                if watts < 300.0 {
                    Some(watts as f32)
                } else {
                    None
                }
            }
            _ => None,
        };

        let power_watts = system_load_w.or(batt_w);

        result = Some(BatteryMetrics {
            charge_pct,
            is_charging,
            external_connected,
            fully_charged,
            power_watts,
            adapter_watts: adapter_w,
            health_pct,
            cycle_count,
            temp_c,
            time_remaining_mins,
        });
    });

    result
}
