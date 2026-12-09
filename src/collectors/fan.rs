use crate::collectors::smc::SmcConnection;
use crate::state::{FanInfo, FanMetrics};

pub fn sample_fans(smc: Option<&SmcConnection>) -> FanMetrics {
    let mut fans = Vec::new();
    let Some(smc) = smc else {
        return FanMetrics { fans };
    };

    let num_fans = smc.read_key_f32("FNum").unwrap_or(0.0).round() as usize;
    let count = num_fans.min(4);
    for idx in 0..count {
        let ac_key = format!("F{}Ac", idx);
        let mx_key = format!("F{}Mx", idx);
        if let Some(rpm) = smc.read_key_f32(&ac_key) {
            if rpm >= 0.0 && rpm < 20_000.0 {
                let max_rpm = smc
                    .read_key_f32(&mx_key)
                    .filter(|&v| v > 100.0 && v < 20_000.0);
                fans.push(FanInfo {
                    index: idx,
                    rpm,
                    max_rpm,
                });
            }
        }
    }
    FanMetrics { fans }
}
