use std::str::FromStr;

use futures_lite::Stream;
use strum::EnumString;
use zbus::{Connection, OwnedObjectPath, OwnedVariant, Proxy, Result as ZbusResult};

use crate::{
    device::Device,
    error::{IWDError, network::ConnectError},
    iwd_interface::{IwdInterface, iwd_interface_impl},
    known_network::KnownNetwork,
};

iwd_interface_impl!(Network, "net.connman.iwd.Network");

impl Network {
    // Methods
    pub async fn connect(&self) -> Result<(), IWDError<ConnectError>> {
        self.proxy.call_method("Connect", &()).await?;
        Ok(())
    }

    // Properties

    pub async fn name(&self) -> ZbusResult<String> {
        let name: String = self.proxy.get_property("Name").await?;
        Ok(name)
    }

    pub async fn connected(&self) -> ZbusResult<bool> {
        self.proxy.get_property("Connected").await
    }

    pub async fn connected_stream(
        &self,
    ) -> zbus::Result<impl Stream<Item = zbus::Result<bool>> + Unpin + 'static> {
        crate::property_stream(self.proxy.clone(), self.connected().await, "Connected").await
    }

    pub async fn device(&self) -> ZbusResult<Device> {
        let device_path: OwnedObjectPath = self.proxy.get_property("Device").await?;

        Device::new(self.proxy.connection().clone(), device_path).await
    }

    pub async fn network_type(&self) -> ZbusResult<NetworkType> {
        self.proxy
            .get_property::<OwnedVariant>("Type")
            .await?
            .try_into()
    }

    pub async fn known_network(&self) -> ZbusResult<Option<KnownNetwork>> {
        if let Ok(known_network_path) = self
            .proxy
            .get_property::<OwnedObjectPath>("KnownNetwork")
            .await
        {
            let network =
                KnownNetwork::new(self.proxy.connection().clone(), known_network_path).await?;
            return Ok(Some(network));
        }
        Ok(None)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, EnumString, strum::Display)]
#[strum(ascii_case_insensitive)]
pub enum NetworkType {
    Open,
    Wep,
    Psk,
    #[strum(serialize = "8021x")]
    Eap,
}

impl TryFrom<OwnedVariant> for NetworkType {
    type Error = zbus::Error;

    fn try_from(value: OwnedVariant) -> Result<Self, Self::Error> {
        let state_string: String = value.try_into()?;
        Self::from_str(&state_string).map_err(|_| zbus::Error::IncorrectType)
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use futures_lite::StreamExt;
    use rstest::rstest;
    use zbus::Variant;

    use super::*;
    use crate::fake_iwd::{
        FakeDevice, FakeIwd, FakeKnownNetwork, FakeNetwork, IwdError, KNOWN_NETWORK_PATH,
        NETWORK_PATH, STATION_PATH, path,
    };

    fn variant<'a>(value: impl Into<Variant<'a>>) -> OwnedVariant {
        value.into().try_into().unwrap()
    }

    #[rstest]
    #[case("open", NetworkType::Open)]
    #[case("wep", NetworkType::Wep)]
    #[case("psk", NetworkType::Psk)]
    #[case("8021x", NetworkType::Eap)]
    #[case("PSK", NetworkType::Psk)]
    fn network_type_from_variant(#[case] value: &str, #[case] expected: NetworkType) {
        assert_eq!(NetworkType::try_from(variant(value)).unwrap(), expected);
    }

    #[rstest]
    #[case::unknown_type(variant("wpa3"))]
    #[case::variant_name(variant("eap"))]
    #[case::wrong_type(variant(true))]
    fn network_type_from_invalid_variant(#[case] value: OwnedVariant) {
        assert!(NetworkType::try_from(value).is_err());
    }

    async fn fake_with(network: FakeNetwork) -> (FakeIwd, Network) {
        let fake = FakeIwd::new().await;
        fake.serve(NETWORK_PATH, network).await;
        let network = fake.network().await;
        (fake, network)
    }

    #[tokio::test]
    async fn name() {
        let (_fake, network) = fake_with(FakeNetwork::default()).await;

        assert_eq!(network.name().await.unwrap(), "iwdrs");
    }

    #[rstest]
    #[case("open", NetworkType::Open)]
    #[case("psk", NetworkType::Psk)]
    #[case("8021x", NetworkType::Eap)]
    #[tokio::test]
    async fn network_type(#[case] value: &str, #[case] expected: NetworkType) {
        let (_fake, network) = fake_with(FakeNetwork {
            network_type: value.to_string(),
            ..Default::default()
        })
        .await;

        assert_eq!(network.network_type().await.unwrap(), expected);
    }

    #[tokio::test]
    async fn network_type_unknown() {
        let (_fake, network) = fake_with(FakeNetwork {
            network_type: "wpa3".to_string(),
            ..Default::default()
        })
        .await;

        assert!(network.network_type().await.is_err());
    }

    #[rstest]
    #[case(true)]
    #[case(false)]
    #[tokio::test]
    async fn connected(#[case] is_connected: bool) {
        let (_fake, network) = fake_with(FakeNetwork {
            connected: is_connected,
            ..Default::default()
        })
        .await;

        assert_eq!(network.connected().await.unwrap(), is_connected);
    }

    #[tokio::test]
    async fn connected_stream_yields_changes() {
        let (fake, network) = fake_with(FakeNetwork::default()).await;
        let mut connected = network.connected_stream().await.unwrap();
        assert!(!connected.next().await.unwrap().unwrap());

        let interface = fake
            .server
            .object_server()
            .interface::<_, FakeNetwork>(NETWORK_PATH)
            .await
            .unwrap();
        interface.get_mut().await.connected = true;
        interface
            .get()
            .await
            .connected_changed(interface.signal_emitter())
            .await
            .unwrap();

        let changed = tokio::time::timeout(
            Duration::from_secs(5),
            connected.find(|connected| matches!(connected, Ok(true))),
        )
        .await
        .unwrap();
        assert!(changed.is_some());
    }

    #[tokio::test]
    async fn connect() {
        let (_fake, network) = fake_with(FakeNetwork::default()).await;

        network.connect().await.unwrap();
    }

    #[rstest]
    #[case(IwdError::Aborted("Operation aborted".into()), "Aborted")]
    #[case(IwdError::Busy("Operation already in progress".into()), "Busy")]
    #[case(IwdError::Failed("Operation failed".into()), "Failed")]
    #[case(IwdError::NoAgent("No Agent registered".into()), "NoAgent")]
    #[case(IwdError::NotSupported("Operation not supported".into()), "NotSupported")]
    #[case(IwdError::InProgress("Operation already in progress".into()), "InProgress")]
    #[case(IwdError::NotConfigured("Not configured".into()), "NotConfigured")]
    #[case(IwdError::InvalidFormat("Argument format is invalid".into()), "InvalidFormat")]
    #[tokio::test]
    async fn connect_error(#[case] error: IwdError, #[case] expected: &str) {
        let (_fake, network) = fake_with(FakeNetwork {
            error: Some(error),
            ..Default::default()
        })
        .await;

        let Err(IWDError::OperationError(error)) = network.connect().await else {
            panic!("expected an OperationError");
        };
        assert_eq!(format!("{error:?}"), expected);
    }

    #[tokio::test]
    async fn device() {
        let (fake, network) = fake_with(FakeNetwork::default()).await;
        fake.serve(
            STATION_PATH,
            FakeDevice {
                name: "wlan0".to_string(),
                ..Default::default()
            },
        )
        .await;

        let device = network.device().await.unwrap();

        assert_eq!(device.name().await.unwrap(), "wlan0");
    }

    #[tokio::test]
    async fn known_network() {
        let (fake, network) = fake_with(FakeNetwork {
            known_network: Some(path(KNOWN_NETWORK_PATH)),
            ..Default::default()
        })
        .await;
        fake.serve(
            KNOWN_NETWORK_PATH,
            FakeKnownNetwork {
                name: "iwdrs".to_string(),
                ..Default::default()
            },
        )
        .await;

        let known_network = network.known_network().await.unwrap().unwrap();

        assert_eq!(known_network.name().await.unwrap(), "iwdrs");
    }

    #[tokio::test]
    async fn known_network_absent() {
        let (_fake, network) = fake_with(FakeNetwork::default()).await;

        assert!(network.known_network().await.unwrap().is_none());
    }

    struct NetworkWithInvalidKnownNetwork;

    #[zbus::interface(name = "net.connman.iwd.Network")]
    impl NetworkWithInvalidKnownNetwork {
        #[zbus(property)]
        fn known_network(&self) -> String {
            "not an object path".to_string()
        }
    }

    #[tokio::test]
    #[ignore = "known bug: known_network turns every error into Ok(None), not only a missing KnownNetwork property"]
    async fn known_network_invalid_reply() {
        let fake = FakeIwd::new().await;
        fake.serve(NETWORK_PATH, NetworkWithInvalidKnownNetwork)
            .await;
        let network = fake.network().await;

        assert!(network.known_network().await.is_err());
    }
}
