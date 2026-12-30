use std::{cmp::Reverse, collections::HashMap, str::FromStr};

use futures_lite::{Stream, StreamExt, stream};
use strum::EnumString;
use zbus::{Connection, OwnedObjectPath, OwnedVariant, Proxy, Variant};

use crate::{
    error::{
        Result as IWDResult,
        network::ConnectError,
        station::{DisconnectError, ScanError, StationDiagnosticsError},
    },
    hidden_network::HiddenNetwork,
    iwd_interface::{IwdInterface, iwd_interface_impl},
    network::{Network, NetworkType},
};

use signal_level_agent::SignalLevelAgentManager;
pub mod diagnostics;
pub mod signal_level_agent;

iwd_interface_impl!(Station, "net.connman.iwd.Station");

impl Station {
    pub async fn is_scanning(&self) -> zbus::Result<bool> {
        let is_scanning: bool = self.proxy.get_property("Scanning").await?;
        Ok(is_scanning)
    }

    pub async fn wait_for_scan_complete(&self) -> zbus::Result<()> {
        let _ = crate::property_stream::<bool>(
            self.proxy.clone(),
            self.is_scanning().await,
            "Scanning",
        )
        .await?
        .skip_while(|scanning| scanning.as_ref().is_ok_and(|scanning| *scanning))
        .next()
        .await
        .ok_or_else(|| zbus::Error::InvalidReply)??;
        Ok(())
    }

    pub async fn state(&self) -> zbus::Result<State> {
        self.proxy
            .get_property::<OwnedVariant>("State")
            .await?
            .try_into()
    }

    pub async fn state_stream(
        &self,
    ) -> zbus::Result<impl Stream<Item = zbus::Result<State>> + Unpin + 'static> {
        crate::property_stream(self.proxy.clone(), self.state().await, "State").await
    }

    pub async fn connected_network(&self) -> zbus::Result<Option<Network>> {
        let state = self.state().await?;
        if matches!(state, State::Connected) {
            let network_path: OwnedObjectPath = self.proxy.get_property("ConnectedNetwork").await?;
            let network = Network::new(self.proxy.connection().clone(), network_path).await?;
            return Ok(Some(network));
        }
        Ok(None)
    }

    pub async fn scan(&self) -> IWDResult<(), ScanError> {
        self.proxy.call_method("Scan", &()).await?;
        Ok(())
    }

    pub async fn disconnect(&self) -> IWDResult<(), DisconnectError> {
        self.proxy.call_method("Disconnect", &()).await?;
        Ok(())
    }

    pub async fn discovered_networks(&self) -> zbus::Result<Vec<(Network, i16)>> {
        let networks = self.proxy.call_method("GetOrderedNetworks", &()).await?;

        let body = networks.body();
        let objects: Vec<(OwnedObjectPath, i16)> = body.deserialize()?;

        let connection = self.proxy.connection().clone();
        let networks = stream::iter(objects)
            .then(|(path, signal_strength)| {
                let connection = connection.clone();
                async move {
                    let network = Network::new(connection, path.clone()).await?;
                    Ok::<_, zbus::Error>((network, signal_strength.to_owned()))
                }
            })
            .try_collect()
            .await?;

        Ok(networks)
    }

    pub async fn get_hidden_networks(&self) -> zbus::Result<Vec<HiddenNetwork>> {
        let networks = self.proxy.call_method("GetHiddenAccessPoints", &()).await?;

        let body = networks.body();
        let networks: Vec<(String, i16, String)> = body.deserialize()?;

        Ok(networks
            .into_iter()
            .map(|(address, signal_strength, network_type)| HiddenNetwork {
                address,
                signal_strength,
                network_type: NetworkType::from_str(&network_type).unwrap(),
            })
            .collect())
    }

    pub async fn connect_hidden_network(&self, ssid: String) -> IWDResult<(), ConnectError> {
        self.proxy
            .call_method("ConnectHiddenNetwork", &(ssid))
            .await?;
        Ok(())
    }

    /// Register the agent object to receive signal strength level change notifications on the provided agent.
    /// The "levels" parameters decides the thresholds in dBm that will generate a call to the
    /// [`crate::station::signal_level_agent::SignalLevelAgent::changed`] method whenever current RSSI crosses any of the values.
    /// The number and distance between requested threshold values is a compromise between resolution and the frequency of system
    /// wakeups and context-switches that are going to be occurring to update the client's signal meter.  Only one agent
    /// can be registered at any time.
    pub async fn register_signal_level_agent(
        &self,
        mut levels: Vec<i16>,
        agent: impl signal_level_agent::SignalLevelAgent,
    ) -> zbus::Result<SignalLevelAgentManager> {
        // Signal level boundaries should be sorted
        levels.sort_by_key(|signal_level| Reverse(*signal_level));

        let interface = signal_level_agent::SignalLevelInterface {
            agent,
            connection: self.proxy.connection().clone(),
            levels: levels.clone(),
        };

        let manager = SignalLevelAgentManager::register_agent(self.clone(), interface).await?;

        self.proxy
            .call_method("RegisterSignalLevelAgent", &(&manager.dbus_path, levels))
            .await?;
        Ok(manager)
    }
}

iwd_interface_impl!(StationDiagnostics, "net.connman.iwd.StationDiagnostic");

impl StationDiagnostics {
    pub async fn get(
        &self,
    ) -> IWDResult<diagnostics::ActiveStationDiagnostics, StationDiagnosticsError> {
        let diagnostic = self.proxy.call_method("GetDiagnostics", &()).await?;

        let body = diagnostic.body();
        let body: HashMap<String, Variant> = body.deserialize()?;

        Ok(diagnostics::ActiveStationDiagnostics::from_zbus_map(body)?)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, EnumString, strum::Display)]
#[strum(ascii_case_insensitive)]
pub enum State {
    Connected,
    Disconnected,
    Connecting,
    Disconnecting,
    Roaming,
}

impl TryFrom<OwnedVariant> for State {
    type Error = zbus::Error;

    fn try_from(value: OwnedVariant) -> Result<Self, Self::Error> {
        let state_string: String = value.try_into()?;
        Self::from_str(&state_string).map_err(|_| zbus::Error::IncorrectType)
    }
}

#[cfg(test)]
mod tests {
    use std::{
        ops::{Bound, RangeBounds},
        sync::{Arc, Mutex},
        time::Duration,
    };

    use rstest::rstest;

    use super::{signal_level_agent::SignalLevelAgent, *};
    use crate::{
        error::IWDError,
        fake_iwd::{
            FakeIwd, FakeNetwork, FakeStation, FakeStationDiagnostics, IwdError, NETWORK_PATH,
            STATION_PATH, path,
        },
    };

    fn variant<'a>(value: impl Into<Variant<'a>>) -> OwnedVariant {
        value.into().try_into().unwrap()
    }

    #[rstest]
    #[case("connected", State::Connected)]
    #[case("disconnected", State::Disconnected)]
    #[case("connecting", State::Connecting)]
    #[case("disconnecting", State::Disconnecting)]
    #[case("roaming", State::Roaming)]
    #[case("Connected", State::Connected)]
    fn state_from_variant(#[case] value: &str, #[case] expected: State) {
        assert_eq!(State::try_from(variant(value)).unwrap(), expected);
    }

    #[rstest]
    #[case::unknown_state(variant("netconfig"))]
    #[case::empty_string(variant(""))]
    #[case::wrong_type(variant(1u32))]
    fn state_from_invalid_variant(#[case] value: OwnedVariant) {
        assert!(State::try_from(value).is_err());
    }

    async fn fake_with(station: FakeStation) -> (FakeIwd, Station) {
        let fake = FakeIwd::new().await;
        fake.serve(STATION_PATH, station).await;
        let station = fake.station().await;
        (fake, station)
    }

    #[rstest]
    #[case("connected", State::Connected)]
    #[case("roaming", State::Roaming)]
    #[case("disconnected", State::Disconnected)]
    #[tokio::test]
    async fn state(#[case] value: &str, #[case] expected: State) {
        let (_fake, station) = fake_with(FakeStation {
            state: value.to_string(),
            ..Default::default()
        })
        .await;

        assert_eq!(station.state().await.unwrap(), expected);
    }

    #[tokio::test]
    async fn state_stream_yields_changes() {
        let (fake, station) = fake_with(FakeStation::default()).await;
        let mut states = station.state_stream().await.unwrap();
        assert_eq!(states.next().await.unwrap().unwrap(), State::Disconnected);

        let station_ref = fake.server.object_server();
        let interface = station_ref
            .interface::<_, FakeStation>(STATION_PATH)
            .await
            .unwrap();
        interface.get_mut().await.state = "connecting".to_string();
        interface
            .get()
            .await
            .state_changed(interface.signal_emitter())
            .await
            .unwrap();

        let changed = tokio::time::timeout(
            Duration::from_secs(5),
            states.find(|state| matches!(state, Ok(State::Connecting))),
        )
        .await
        .unwrap();
        assert!(changed.is_some());
    }

    #[rstest]
    #[case(true)]
    #[case(false)]
    #[tokio::test]
    async fn is_scanning(#[case] scanning: bool) {
        let (_fake, station) = fake_with(FakeStation {
            scanning,
            ..Default::default()
        })
        .await;

        assert_eq!(station.is_scanning().await.unwrap(), scanning);
    }

    #[tokio::test]
    async fn wait_for_scan_complete_returns_when_not_scanning() {
        let (_fake, station) = fake_with(FakeStation::default()).await;

        tokio::time::timeout(Duration::from_secs(5), station.wait_for_scan_complete())
            .await
            .unwrap()
            .unwrap();
    }

    #[tokio::test]
    async fn wait_for_scan_complete_waits_for_scan_to_finish() {
        let (fake, station) = fake_with(FakeStation {
            scanning: true,
            ..Default::default()
        })
        .await;
        assert!(station.is_scanning().await.unwrap());

        let interface = fake
            .server
            .object_server()
            .interface::<_, FakeStation>(STATION_PATH)
            .await
            .unwrap();
        let finish_scan = async {
            interface.get_mut().await.scanning = false;
            interface
                .get()
                .await
                .scanning_changed(interface.signal_emitter())
                .await
                .unwrap();
        };

        let (result, ()) = tokio::time::timeout(
            Duration::from_secs(5),
            futures_lite::future::zip(station.wait_for_scan_complete(), finish_scan),
        )
        .await
        .unwrap();
        result.unwrap();
    }

    #[tokio::test]
    async fn connected_network_when_connected() {
        let (fake, station) = fake_with(FakeStation {
            state: "connected".to_string(),
            connected_network: Some(path(NETWORK_PATH)),
            ..Default::default()
        })
        .await;
        fake.serve(NETWORK_PATH, FakeNetwork::default()).await;

        let network = station.connected_network().await.unwrap().unwrap();

        assert_eq!(network.name().await.unwrap(), "iwdrs");
    }

    #[rstest]
    #[case("disconnected")]
    #[case("connecting")]
    #[case("roaming")]
    #[tokio::test]
    async fn connected_network_when_not_connected(#[case] state: &str) {
        let (_fake, station) = fake_with(FakeStation {
            state: state.to_string(),
            connected_network: Some(path(NETWORK_PATH)),
            ..Default::default()
        })
        .await;

        assert!(station.connected_network().await.unwrap().is_none());
    }

    #[tokio::test]
    async fn scan() {
        let (_fake, station) = fake_with(FakeStation::default()).await;

        station.scan().await.unwrap();
    }

    #[rstest]
    #[case(IwdError::Busy("Operation already in progress".into()), "Busy")]
    #[case(IwdError::InProgress("Operation already in progress".into()), "Busy")]
    #[case(IwdError::Failed("Operation failed".into()), "Failed")]
    #[tokio::test]
    async fn scan_error(#[case] error: IwdError, #[case] expected: &str) {
        let (_fake, station) = fake_with(FakeStation {
            error: Some(error),
            ..Default::default()
        })
        .await;

        let Err(IWDError::OperationError(error)) = station.scan().await else {
            panic!("expected an OperationError");
        };
        assert_eq!(format!("{error:?}"), expected);
    }

    #[tokio::test]
    async fn disconnect() {
        let (_fake, station) = fake_with(FakeStation::default()).await;

        station.disconnect().await.unwrap();
    }

    #[rstest]
    #[case(IwdError::Busy("Operation already in progress".into()), "Busy")]
    #[case(IwdError::Failed("Operation failed".into()), "Failed")]
    #[case(IwdError::NotConnected("Not connected".into()), "NotConnected")]
    #[tokio::test]
    async fn disconnect_error(#[case] error: IwdError, #[case] expected: &str) {
        let (_fake, station) = fake_with(FakeStation {
            error: Some(error),
            ..Default::default()
        })
        .await;

        let Err(IWDError::OperationError(error)) = station.disconnect().await else {
            panic!("expected an OperationError");
        };
        assert_eq!(format!("{error:?}"), expected);
    }

    #[tokio::test]
    async fn discovered_networks() {
        let (fake, station) = fake_with(FakeStation {
            ordered_networks: vec![(path(NETWORK_PATH), -5400)],
            ..Default::default()
        })
        .await;
        fake.serve(NETWORK_PATH, FakeNetwork::default()).await;

        let networks = station.discovered_networks().await.unwrap();

        assert_eq!(networks.len(), 1);
        assert_eq!(networks[0].0.name().await.unwrap(), "iwdrs");
        assert_eq!(networks[0].1, -5400);
    }

    #[tokio::test]
    async fn discovered_networks_empty() {
        let (_fake, station) = fake_with(FakeStation::default()).await;

        assert!(station.discovered_networks().await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn get_hidden_networks() {
        let (_fake, station) = fake_with(FakeStation {
            hidden_access_points: vec![
                ("aa:bb:cc:dd:ee:ff".to_string(), -6000, "psk".to_string()),
                ("11:22:33:44:55:66".to_string(), -7000, "8021x".to_string()),
            ],
            ..Default::default()
        })
        .await;

        let networks = station.get_hidden_networks().await.unwrap();

        assert_eq!(networks.len(), 2);
        assert_eq!(networks[0].address, "aa:bb:cc:dd:ee:ff");
        assert_eq!(networks[0].signal_strength, -6000);
        assert_eq!(networks[0].network_type, NetworkType::Psk);
        assert_eq!(networks[1].network_type, NetworkType::Eap);
    }

    #[tokio::test]
    #[ignore = "known bug: get_hidden_networks panics on an unknown network type instead of returning an error"]
    async fn get_hidden_networks_unknown_type() {
        let (_fake, station) = fake_with(FakeStation {
            hidden_access_points: vec![(
                "aa:bb:cc:dd:ee:ff".to_string(),
                -6000,
                "wpa3".to_string(),
            )],
            ..Default::default()
        })
        .await;

        assert!(station.get_hidden_networks().await.is_err());
    }

    #[tokio::test]
    async fn connect_hidden_network() {
        let connects = Arc::new(Mutex::new(Vec::new()));
        let (_fake, station) = fake_with(FakeStation {
            hidden_network_connects: connects.clone(),
            ..Default::default()
        })
        .await;

        station
            .connect_hidden_network("hidden-ssid".to_string())
            .await
            .unwrap();

        assert_eq!(*connects.lock().unwrap(), ["hidden-ssid"]);
    }

    #[rstest]
    #[case(IwdError::NotConfigured("Not configured".into()), "NotConfigured")]
    #[case(IwdError::Aborted("Operation aborted".into()), "Aborted")]
    #[tokio::test]
    async fn connect_hidden_network_error(#[case] error: IwdError, #[case] expected: &str) {
        let (_fake, station) = fake_with(FakeStation {
            error: Some(error),
            ..Default::default()
        })
        .await;

        let Err(IWDError::OperationError(error)) = station
            .connect_hidden_network("hidden-ssid".to_string())
            .await
        else {
            panic!("expected an OperationError");
        };
        assert_eq!(format!("{error:?}"), expected);
    }

    type Levels = Arc<Mutex<Vec<(Bound<i16>, Bound<i16>)>>>;

    struct RecordingAgent(Levels);

    impl SignalLevelAgent for RecordingAgent {
        fn changed(&self, _station: &Station, signal_level: impl RangeBounds<i16>) {
            self.0.lock().unwrap().push((
                signal_level.start_bound().cloned(),
                signal_level.end_bound().cloned(),
            ));
        }
    }

    #[rstest]
    #[case::strongest(0, Bound::Included(-40), Bound::Unbounded)]
    #[case::middle(1, Bound::Included(-50), Bound::Excluded(-40))]
    #[case::weak(2, Bound::Included(-60), Bound::Excluded(-50))]
    #[case::weakest(3, Bound::Unbounded, Bound::Excluded(-60))]
    #[tokio::test]
    async fn signal_level_agent_changed(
        #[case] level: u8,
        #[case] min: Bound<i16>,
        #[case] max: Bound<i16>,
    ) {
        let registered = Arc::new(Mutex::new(None));
        let (fake, station) = fake_with(FakeStation {
            signal_level_agent: registered.clone(),
            ..Default::default()
        })
        .await;
        let levels = Levels::default();

        let manager = station
            .register_signal_level_agent(vec![-60, -40, -50], RecordingAgent(levels.clone()))
            .await
            .unwrap();

        let (agent_path, registered_levels) = registered.lock().unwrap().clone().unwrap();
        assert_eq!(agent_path, manager.dbus_path);
        assert_eq!(registered_levels, [-40, -50, -60]);

        fake.server
            .call_method(
                None::<&str>,
                &agent_path,
                Some("net.connman.iwd.SignalLevelAgent"),
                "Changed",
                &(path(STATION_PATH), level),
            )
            .await
            .unwrap();
        assert_eq!(*levels.lock().unwrap(), [(min, max)]);

        manager.unregister().await.unwrap();
        assert!(registered.lock().unwrap().is_none());
    }

    #[tokio::test]
    async fn diagnostics() {
        let fake = FakeIwd::new().await;
        fake.serve(
            STATION_PATH,
            FakeStationDiagnostics {
                diagnostics: HashMap::from([
                    ("ConnectedBss".to_string(), variant("aa:bb:cc:dd:ee:ff")),
                    ("Frequency".to_string(), variant(2412u32)),
                    ("Security".to_string(), variant("WPA3-Personal")),
                    ("RSSI".to_string(), variant(-48i16)),
                ]),
                error: None,
            },
        )
        .await;
        let diagnostics = StationDiagnostics::new(fake.client.clone(), path(STATION_PATH))
            .await
            .unwrap();

        let diagnostics = diagnostics.get().await.unwrap();

        assert_eq!(diagnostics.connected_bss, "aa:bb:cc:dd:ee:ff");
        assert_eq!(diagnostics.frequency_mhz, 2412);
        assert_eq!(diagnostics.rssi, Some(-48));
    }

    #[tokio::test]
    async fn diagnostics_error() {
        let fake = FakeIwd::new().await;
        fake.serve(
            STATION_PATH,
            FakeStationDiagnostics {
                error: Some(IwdError::NotConnected("Not connected".into())),
                ..Default::default()
            },
        )
        .await;
        let diagnostics = StationDiagnostics::new(fake.client.clone(), path(STATION_PATH))
            .await
            .unwrap();

        assert!(matches!(
            diagnostics.get().await,
            Err(IWDError::OperationError(
                StationDiagnosticsError::NotConnected
            ))
        ));
    }
}
