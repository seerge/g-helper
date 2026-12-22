//! Pure temperature helpers from app/Helpers/TempHelper.cs.

pub fn celsius_to_fahrenheit(celsius: f64) -> f64 {
    celsius * 9.0 / 5.0 + 32.0
}

pub fn format_temperature(celsius: f64, fahrenheit: bool) -> String {
    if fahrenheit {
        format!("{:.0}°F", celsius_to_fahrenheit(celsius).round_ties_even())
    } else {
        format!("{:.0}°C", celsius.round_ties_even())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn converts_celsius_to_fahrenheit() {
        assert_eq!(celsius_to_fahrenheit(0.0), 32.0);
        assert_eq!(celsius_to_fahrenheit(100.0), 212.0);
    }

    #[test]
    fn formats_rounded_values_with_the_selected_unit() {
        assert_eq!(format_temperature(21.5, false), "22°C");
        assert_eq!(format_temperature(21.5, true), "71°F");
        assert_eq!(format_temperature(20.5, false), "20°C");
    }
}
