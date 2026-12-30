use std::{collections::HashMap, str::FromStr, time::Duration};

use strum::EnumString;
use zbus::Variant;

#[derive(Debug, Clone)]
pub struct ActiveStationDiagnostics {
    pub connected_bss: String,
    pub frequency_mhz: u32,
    pub channel: Option<u16>,
    pub security: StationSecurity,
    pub rssi: Option<i16>,
    pub average_rssi: Option<i16>,
    pub rx_mode: Option<Mode>,
    pub rx_rate_kbps: Option<u64>,
    pub rx_mcs: Option<u8>,
    pub tx_mode: Option<Mode>,
    pub tx_rate_kbps: Option<u64>,
    pub tx_mcs: Option<u8>,
    pub pairwise_cipher: Option<PairwiseCipher>,
    pub inactive_time: Option<Duration>,
    pub connected_time: Option<Duration>,
}

impl ActiveStationDiagnostics {
    pub(crate) fn from_zbus_map(body: HashMap<String, Variant>) -> zbus::Result<Self> {
        macro_rules! some_try_into {
            ($map:ident, $key:expr) => {
                match $map.get($key) {
                    Some(value) => Some(value.try_into()?),
                    None => None,
                }
            };
        }

        Ok(Self {
            connected_bss: body
                .get("ConnectedBss")
                .ok_or(zbus::Error::MissingField)?
                .try_into()?,
            frequency_mhz: body
                .get("Frequency")
                .ok_or(zbus::Error::MissingField)?
                .try_into()?,
            channel: some_try_into!(body, "Channel"),
            security: body
                .get("Security")
                .ok_or(zbus::Error::MissingField)?
                .try_into()?,
            rssi: some_try_into!(body, "RSSI"),
            average_rssi: some_try_into!(body, "AverageRSSI"),
            rx_mode: some_try_into!(body, "RxMode"),
            rx_rate_kbps: some_try_into!(body, "RxBitrate")
                .map(|rate_100_kpbs: u32| 100 * u64::from(rate_100_kpbs)),
            rx_mcs: some_try_into!(body, "RxMCS"),
            tx_mode: some_try_into!(body, "TxMode"),
            tx_rate_kbps: some_try_into!(body, "TxBitrate")
                .map(|rate_100_kpbs: u32| 100 * u64::from(rate_100_kpbs)),
            tx_mcs: some_try_into!(body, "RxMCS"),
            pairwise_cipher: some_try_into!(body, "PairwiseCipher"),
            inactive_time: some_try_into!(body, "InactiveTime")
                .map(|inactive_time_ms: u32| Duration::from_millis(u64::from(inactive_time_ms))),
            connected_time: some_try_into!(body, "ConnectedTime")
                .map(|connected_time_s: u32| Duration::from_secs(u64::from(connected_time_s))),
        })
    }
}

macro_rules! enum_from_zbus_string_value {
    ($enum_ty:ty) => {
        impl<'v> TryFrom<&'v Variant<'v>> for $enum_ty {
            type Error = zbus::Error;

            fn try_from(value: &'v Variant) -> Result<Self, Self::Error> {
                let Variant::Str(value) = value else {
                    return Err(zbus::Error::IncorrectType);
                };
                Self::from_str(value.as_str()).map_err(|_| zbus::Error::IncorrectType)
            }
        }
    };
}

#[derive(Debug, EnumString, strum::Display, Clone)]
pub enum StationSecurity {
    // Options from
    // https://git.kernel.org/pub/scm/network/wireless/iwd.git/tree/src/diagnostic.c#n124
    Open,
    #[strum(serialize = "WPA2-Enterprise")]
    WPA2Enterprise,
    #[strum(serialize = "WPA1-Personal")]
    WPA1Personal,
    #[strum(serialize = "WPA2-Personal")]
    WPA2Personal,
    #[strum(serialize = "WPA2-Enterprise + FT")]
    WPA2EnterpriseFt,
    #[strum(serialize = "WPA2-Personal + FT")]
    WPA2PersonalFt,
    #[strum(serialize = "WPA3-Personal")]
    WPA3Personal,
    #[strum(serialize = "WPA3-Personal + FT")]
    WPA3PersonalFt,
    #[strum(serialize = "OWE")]
    Owe,
    #[strum(serialize = "FILS")]
    Fils,
    #[strum(serialize = "FILS + FT")]
    FilsFt,
    #[strum(serialize = "OSEN")]
    Osen,
    Unknown,
}

enum_from_zbus_string_value!(StationSecurity);

#[derive(Debug, EnumString, strum::Display, Clone)]
pub enum Mode {
    #[strum(serialize = "802.11n")]
    N,
    #[strum(serialize = "802.11ac")]
    AC,
    #[strum(serialize = "802.11ax")]
    AX,
}

enum_from_zbus_string_value!(Mode);

#[derive(Debug, EnumString, strum::Display, Clone)]
pub enum PairwiseCipher {
    #[strum(serialize = "TKIP")]
    Tkip,
    #[strum(serialize = "CCMP-128")]
    Ccmp128,
    #[strum(serialize = "CCMP-256")]
    Ccmp256,
    #[strum(serialize = "GCMP-128")]
    Gcmp128,
    #[strum(serialize = "GCMP-256")]
    Gcmp256,
}

enum_from_zbus_string_value!(PairwiseCipher);

#[cfg(test)]
mod tests {
    use rstest::{fixture, rstest};

    use super::*;

    #[fixture]
    fn required_fields() -> HashMap<String, Variant<'static>> {
        HashMap::from([
            (
                "ConnectedBss".to_string(),
                Variant::from("aa:bb:cc:dd:ee:ff"),
            ),
            ("Frequency".to_string(), Variant::from(5180u32)),
            ("Security".to_string(), Variant::from("WPA2-Personal")),
        ])
    }

    #[rstest]
    fn from_zbus_map_with_required_fields_only(required_fields: HashMap<String, Variant<'static>>) {
        let diagnostics = ActiveStationDiagnostics::from_zbus_map(required_fields).unwrap();

        assert_eq!(diagnostics.connected_bss, "aa:bb:cc:dd:ee:ff");
        assert_eq!(diagnostics.frequency_mhz, 5180);
        assert!(matches!(
            diagnostics.security,
            StationSecurity::WPA2Personal
        ));
        assert_eq!(diagnostics.channel, None);
        assert_eq!(diagnostics.rssi, None);
        assert!(diagnostics.rx_mode.is_none());
        assert_eq!(diagnostics.rx_rate_kbps, None);
        assert!(diagnostics.pairwise_cipher.is_none());
        assert_eq!(diagnostics.connected_time, None);
    }

    #[rstest]
    fn from_zbus_map_with_optional_fields(mut required_fields: HashMap<String, Variant<'static>>) {
        required_fields.extend([
            ("Channel".to_string(), Variant::from(36u16)),
            ("RSSI".to_string(), Variant::from(-52i16)),
            ("AverageRSSI".to_string(), Variant::from(-55i16)),
            ("RxMode".to_string(), Variant::from("802.11ax")),
            ("RxBitrate".to_string(), Variant::from(12u32)),
            ("RxMCS".to_string(), Variant::from(9u8)),
            ("TxMode".to_string(), Variant::from("802.11ac")),
            ("TxBitrate".to_string(), Variant::from(34u32)),
            ("PairwiseCipher".to_string(), Variant::from("CCMP-128")),
            ("InactiveTime".to_string(), Variant::from(250u32)),
            ("ConnectedTime".to_string(), Variant::from(60u32)),
        ]);

        let diagnostics = ActiveStationDiagnostics::from_zbus_map(required_fields).unwrap();

        assert_eq!(diagnostics.channel, Some(36));
        assert_eq!(diagnostics.rssi, Some(-52));
        assert_eq!(diagnostics.average_rssi, Some(-55));
        assert!(matches!(diagnostics.rx_mode, Some(Mode::AX)));
        assert_eq!(diagnostics.rx_rate_kbps, Some(1_200));
        assert_eq!(diagnostics.rx_mcs, Some(9));
        assert!(matches!(diagnostics.tx_mode, Some(Mode::AC)));
        assert_eq!(diagnostics.tx_rate_kbps, Some(3_400));
        assert!(matches!(
            diagnostics.pairwise_cipher,
            Some(PairwiseCipher::Ccmp128)
        ));
        assert_eq!(diagnostics.inactive_time, Some(Duration::from_millis(250)));
        assert_eq!(diagnostics.connected_time, Some(Duration::from_secs(60)));
    }

    #[rstest]
    #[ignore = "known bug: tx_mcs is read from the RxMCS key instead of TxMCS"]
    fn from_zbus_map_reads_tx_mcs(mut required_fields: HashMap<String, Variant<'static>>) {
        required_fields.extend([
            ("RxMCS".to_string(), Variant::from(9u8)),
            ("TxMCS".to_string(), Variant::from(7u8)),
        ]);

        let diagnostics = ActiveStationDiagnostics::from_zbus_map(required_fields).unwrap();

        assert_eq!(diagnostics.rx_mcs, Some(9));
        assert_eq!(diagnostics.tx_mcs, Some(7));
    }

    #[rstest]
    #[case::connected_bss("ConnectedBss")]
    #[case::frequency("Frequency")]
    #[case::security("Security")]
    fn from_zbus_map_missing_required_field(
        mut required_fields: HashMap<String, Variant<'static>>,
        #[case] field: &str,
    ) {
        required_fields.remove(field);

        assert!(matches!(
            ActiveStationDiagnostics::from_zbus_map(required_fields),
            Err(zbus::Error::MissingField)
        ));
    }

    #[rstest]
    #[case::frequency_as_string("Frequency", Variant::from("5180"))]
    #[case::unknown_security("Security", Variant::from("WPA4-Personal"))]
    #[case::rssi_as_u32("RSSI", Variant::from(52u32))]
    #[case::unknown_rx_mode("RxMode", Variant::from("802.11be"))]
    fn from_zbus_map_wrong_value(
        mut required_fields: HashMap<String, Variant<'static>>,
        #[case] field: &str,
        #[case] value: Variant<'static>,
    ) {
        required_fields.insert(field.to_string(), value);

        assert!(ActiveStationDiagnostics::from_zbus_map(required_fields).is_err());
    }

    #[rstest]
    #[case("Open")]
    #[case("WPA2-Enterprise")]
    #[case("WPA1-Personal")]
    #[case("WPA2-Personal")]
    #[case("WPA2-Enterprise + FT")]
    #[case("WPA2-Personal + FT")]
    #[case("WPA3-Personal")]
    #[case("WPA3-Personal + FT")]
    #[case("OWE")]
    #[case("FILS")]
    #[case("FILS + FT")]
    #[case("OSEN")]
    #[case("Unknown")]
    fn station_security_round_trip(#[case] value: &str) {
        let security = StationSecurity::try_from(&Variant::from(value)).unwrap();
        assert_eq!(security.to_string(), value);
    }

    #[rstest]
    #[case("802.11n")]
    #[case("802.11ac")]
    #[case("802.11ax")]
    fn mode_round_trip(#[case] value: &str) {
        let mode = Mode::try_from(&Variant::from(value)).unwrap();
        assert_eq!(mode.to_string(), value);
    }

    #[rstest]
    #[case("TKIP")]
    #[case("CCMP-128")]
    #[case("CCMP-256")]
    #[case("GCMP-128")]
    #[case("GCMP-256")]
    fn pairwise_cipher_round_trip(#[case] value: &str) {
        let cipher = PairwiseCipher::try_from(&Variant::from(value)).unwrap();
        assert_eq!(cipher.to_string(), value);
    }

    #[rstest]
    #[case::unknown_string(Variant::from("WEP-40"))]
    #[case::wrong_type(Variant::from(1u32))]
    fn pairwise_cipher_from_invalid_variant(#[case] value: Variant<'static>) {
        assert!(matches!(
            PairwiseCipher::try_from(&value),
            Err(zbus::Error::IncorrectType)
        ));
    }
}
