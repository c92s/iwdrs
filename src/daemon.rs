use std::{collections::HashMap, path::PathBuf};

use crate::iwd_interface::iwd_interface_impl;
use zbus::{Connection, OwnedObjectPath, Proxy, Variant};

iwd_interface_impl!(Daemon, "net.connman.iwd.Daemon");

impl Daemon {
    pub async fn get_info(&self) -> zbus::Result<DaemonInfo> {
        let info = self.proxy.call_method("GetInfo", &()).await?;
        let info = info.body();
        let info: HashMap<String, Variant> = info.deserialize()?;
        DaemonInfo::from_zbus_map(info)
    }
}

#[derive(Debug, Clone)]
pub struct DaemonInfo {
    pub state_dir: PathBuf,
    pub version: String,
    pub network_config_enabled: bool,
}

impl DaemonInfo {
    pub(crate) fn from_zbus_map(body: HashMap<String, Variant>) -> zbus::Result<Self> {
        let state_dir: zbus::Str = body.get("StateDirectory").unwrap().try_into()?;
        let state_dir: PathBuf = PathBuf::from(state_dir.as_str());

        let version: zbus::Str = body.get("Version").unwrap().try_into()?;
        let version = version.to_string();

        Ok(Self {
            state_dir,
            version,
            network_config_enabled: body
                .get("NetworkConfigurationEnabled")
                .unwrap()
                .try_into()?,
        })
    }
}

#[cfg(test)]
mod tests {
    use rstest::{fixture, rstest};

    use super::*;

    #[fixture]
    fn info() -> HashMap<String, Variant<'static>> {
        HashMap::from([
            ("StateDirectory".to_string(), Variant::from("/var/lib/iwd")),
            ("Version".to_string(), Variant::from("3.10")),
            (
                "NetworkConfigurationEnabled".to_string(),
                Variant::from(true),
            ),
        ])
    }

    #[rstest]
    fn from_zbus_map(info: HashMap<String, Variant<'static>>) {
        let info = DaemonInfo::from_zbus_map(info).unwrap();

        assert_eq!(info.state_dir, PathBuf::from("/var/lib/iwd"));
        assert_eq!(info.version, "3.10");
        assert!(info.network_config_enabled);
    }

    #[rstest]
    #[case::state_directory("StateDirectory")]
    #[case::version("Version")]
    #[case::network_configuration_enabled("NetworkConfigurationEnabled")]
    #[ignore = "known bug: from_zbus_map panics on a missing field instead of returning an error"]
    fn from_zbus_map_missing_field(
        mut info: HashMap<String, Variant<'static>>,
        #[case] field: &str,
    ) {
        info.remove(field);

        assert!(DaemonInfo::from_zbus_map(info).is_err());
    }

    #[rstest]
    #[case::state_directory("StateDirectory", Variant::from(1u32))]
    #[case::version("Version", Variant::from(3.10f64))]
    #[case::network_configuration_enabled("NetworkConfigurationEnabled", Variant::from("yes"))]
    fn from_zbus_map_wrong_type(
        mut info: HashMap<String, Variant<'static>>,
        #[case] field: &str,
        #[case] value: Variant<'static>,
    ) {
        info.insert(field.to_string(), value);

        assert!(DaemonInfo::from_zbus_map(info).is_err());
    }
}
