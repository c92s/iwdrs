use std::collections::HashMap;
use zbus::{Connection, OwnedObjectPath, Proxy, Variant};

use crate::{
    error::{
        Result as IWDResult,
        access_point::{AccessPointStartError, AccessPointStopError, ScanError, StartProfileError},
    },
    iwd_interface::iwd_interface_impl,
};

iwd_interface_impl!(AccessPoint, "net.connman.iwd.AccessPoint");

impl AccessPoint {
    // Methods
    pub async fn start(&self, ssid: &str, psk: &str) -> IWDResult<(), AccessPointStartError> {
        self.proxy.call_method("Start", &(ssid, psk)).await?;
        Ok(())
    }

    pub async fn stop(&self) -> IWDResult<(), AccessPointStopError> {
        self.proxy.call_method("Stop", &()).await?;
        Ok(())
    }

    pub async fn start_profile(&self, ssid: &str) -> IWDResult<(), StartProfileError> {
        self.proxy.call_method("StartProfile", &(ssid)).await?;
        Ok(())
    }

    pub async fn scan(&self) -> IWDResult<(), ScanError> {
        self.proxy.call_method("Scan", &()).await?;
        Ok(())
    }

    pub async fn networks(&self) -> zbus::Result<Vec<HashMap<String, String>>> {
        let networks = self.proxy.call_method("GetOrderedNetworks", &()).await?;
        let body = networks.body();
        let body: Vec<HashMap<String, Variant>> = body.deserialize()?;
        let body = body
            .into_iter()
            .map(|map| {
                map.into_iter()
                    .map(|(k, v)| (k, v.to_string()))
                    .collect::<HashMap<String, String>>()
            })
            .collect::<Vec<HashMap<String, String>>>();

        Ok(body)
    }

    // Proprieties
    pub async fn has_started(&self) -> zbus::Result<bool> {
        let has_started: bool = self.proxy.get_property("Started").await?;
        Ok(has_started)
    }

    pub async fn frequency(&self) -> zbus::Result<Option<u32>> {
        Ok(self.proxy.get_property("Frequency").await.ok())
    }

    pub async fn is_scanning(&self) -> zbus::Result<bool> {
        let is_scanning: bool = self.proxy.get_property("Scanning").await?;
        Ok(is_scanning)
    }

    pub async fn name(&self) -> zbus::Result<Option<String>> {
        Ok(self.proxy.get_property("Name").await.ok())
    }

    pub async fn pairwise_ciphers(&self) -> zbus::Result<Option<Vec<String>>> {
        Ok(self.proxy.get_property("PairwiseCiphers").await.ok())
    }

    pub async fn group_cipher(&self) -> zbus::Result<Option<String>> {
        Ok(self.proxy.get_property("GroupCipher").await.ok())
    }
}

iwd_interface_impl!(
    AccessPointDiagnostics,
    "net.connman.iwd.AccessPointDiagnostic"
);

impl AccessPointDiagnostics {
    pub async fn get(&self) -> zbus::Result<Vec<HashMap<String, String>>> {
        let diagnostic = self.proxy.call_method("GetDiagnostics", &()).await?;

        let body = diagnostic.body();
        let body: Vec<HashMap<String, Variant>> = body.deserialize()?;
        let body = body
            .into_iter()
            .map(|map| {
                map.into_iter()
                    .map(|(k, v)| (k, v.to_string()))
                    .collect::<HashMap<String, String>>()
            })
            .collect::<Vec<HashMap<String, String>>>();

        Ok(body)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use rstest::rstest;
    use zbus::OwnedVariant;

    use super::*;
    use crate::{
        error::IWDError,
        fake_iwd::{
            FakeAccessPoint, FakeAccessPointDiagnostics, FakeIwd, IwdError, STATION_PATH, path,
        },
        iwd_interface::IwdInterface,
    };

    async fn fake_with(access_point: FakeAccessPoint) -> (FakeIwd, AccessPoint) {
        let fake = FakeIwd::new().await;
        fake.serve(STATION_PATH, access_point).await;
        let access_point = AccessPoint::new(fake.client.clone(), path(STATION_PATH))
            .await
            .unwrap();
        (fake, access_point)
    }

    fn variant<'a>(value: impl Into<Variant<'a>>) -> OwnedVariant {
        value.into().try_into().unwrap()
    }

    #[tokio::test]
    async fn methods() {
        let calls = Arc::new(Mutex::new(Vec::new()));
        let (_fake, access_point) = fake_with(FakeAccessPoint {
            calls: Arc::clone(&calls),
            ..Default::default()
        })
        .await;

        access_point.start("iwdrs", "secret123").await.unwrap();
        access_point.start_profile("iwdrs").await.unwrap();
        access_point.scan().await.unwrap();
        access_point.stop().await.unwrap();

        assert_eq!(
            *calls.lock().unwrap(),
            [
                "Start(iwdrs, secret123)",
                "StartProfile(iwdrs)",
                "Scan",
                "Stop"
            ]
        );
    }

    fn fake_failing_with(error: IwdError) -> FakeAccessPoint {
        FakeAccessPoint {
            error: Some(error),
            ..Default::default()
        }
    }

    #[rstest]
    #[case(IwdError::Failed("Operation failed".into()), "Failed")]
    #[case(IwdError::InvalidArguments("Argument type is wrong".into()), "InvalidArguments")]
    #[case(IwdError::AlreadyExists("Object already exists".into()), "AlreadyExists")]
    #[tokio::test]
    async fn start_error(#[case] error: IwdError, #[case] expected: &str) {
        let (_fake, access_point) = fake_with(fake_failing_with(error)).await;

        let Err(IWDError::OperationError(error)) = access_point.start("iwdrs", "secret123").await
        else {
            panic!("expected an OperationError");
        };
        assert_eq!(format!("{error:?}"), expected);
    }

    #[rstest]
    #[case(IwdError::Busy("Operation already in progress".into()), "Busy")]
    #[case(IwdError::Failed("Operation failed".into()), "Failed")]
    #[case(IwdError::InvalidArguments("Argument type is wrong".into()), "InvalidArguments")]
    #[tokio::test]
    async fn stop_error(#[case] error: IwdError, #[case] expected: &str) {
        let (_fake, access_point) = fake_with(fake_failing_with(error)).await;

        let Err(IWDError::OperationError(error)) = access_point.stop().await else {
            panic!("expected an OperationError");
        };
        assert_eq!(format!("{error:?}"), expected);
    }

    #[rstest]
    #[case(IwdError::Busy("Operation already in progress".into()), "Busy")]
    #[case(IwdError::AlreadyExists("Object already exists".into()), "AlreadyExists")]
    #[case(IwdError::NotFound("Object not found".into()), "NotFound")]
    #[tokio::test]
    async fn start_profile_error(#[case] error: IwdError, #[case] expected: &str) {
        let (_fake, access_point) = fake_with(fake_failing_with(error)).await;

        let Err(IWDError::OperationError(error)) = access_point.start_profile("iwdrs").await else {
            panic!("expected an OperationError");
        };
        assert_eq!(format!("{error:?}"), expected);
    }

    #[rstest]
    #[case(IwdError::NotAvailable("Operation not available".into()), "NotAvailable")]
    #[case(IwdError::NotSupported("Operation not supported".into()), "NotSupported")]
    #[case(IwdError::Busy("Operation already in progress".into()), "Busy")]
    #[case(IwdError::Failed("Operation failed".into()), "Failed")]
    #[tokio::test]
    async fn scan_error(#[case] error: IwdError, #[case] expected: &str) {
        let (_fake, access_point) = fake_with(fake_failing_with(error)).await;

        let Err(IWDError::OperationError(error)) = access_point.scan().await else {
            panic!("expected an OperationError");
        };
        assert_eq!(format!("{error:?}"), expected);
    }

    #[tokio::test]
    async fn properties_of_started_access_point() {
        let (_fake, access_point) = fake_with(FakeAccessPoint {
            started: true,
            scanning: true,
            frequency: Some(2437),
            name: Some("iwdrs".to_string()),
            pairwise_ciphers: Some(vec!["CCMP-128".to_string()]),
            group_cipher: Some("CCMP-128".to_string()),
            ..Default::default()
        })
        .await;

        assert!(access_point.has_started().await.unwrap());
        assert!(access_point.is_scanning().await.unwrap());
        assert_eq!(access_point.frequency().await.unwrap(), Some(2437));
        assert_eq!(access_point.name().await.unwrap().as_deref(), Some("iwdrs"));
        assert_eq!(
            access_point.pairwise_ciphers().await.unwrap(),
            Some(vec!["CCMP-128".to_string()])
        );
        assert_eq!(
            access_point.group_cipher().await.unwrap().as_deref(),
            Some("CCMP-128")
        );
    }

    #[tokio::test]
    async fn properties_of_stopped_access_point() {
        let (_fake, access_point) = fake_with(FakeAccessPoint::default()).await;

        assert!(!access_point.has_started().await.unwrap());
        assert!(!access_point.is_scanning().await.unwrap());
        assert_eq!(access_point.frequency().await.unwrap(), None);
        assert_eq!(access_point.name().await.unwrap(), None);
        assert_eq!(access_point.pairwise_ciphers().await.unwrap(), None);
        assert_eq!(access_point.group_cipher().await.unwrap(), None);
    }

    #[tokio::test]
    async fn networks() {
        let (_fake, access_point) = fake_with(FakeAccessPoint {
            ordered_networks: vec![HashMap::from([
                ("Name".to_string(), variant("neighbour")),
                ("SignalStrength".to_string(), variant(-5400i16)),
                ("Type".to_string(), variant("psk")),
            ])],
            ..Default::default()
        })
        .await;

        let networks = access_point.networks().await.unwrap();

        assert_eq!(
            networks,
            [HashMap::from([
                ("Name".to_string(), "\"neighbour\"".to_string()),
                ("SignalStrength".to_string(), "int16 -5400".to_string()),
                ("Type".to_string(), "\"psk\"".to_string()),
            ])]
        );
    }

    #[tokio::test]
    async fn diagnostics() {
        let fake = FakeIwd::new().await;
        fake.serve(
            STATION_PATH,
            FakeAccessPointDiagnostics {
                diagnostics: vec![HashMap::from([
                    ("Address".to_string(), variant("aa:bb:cc:dd:ee:ff")),
                    ("RSSI".to_string(), variant(-50i16)),
                ])],
            },
        )
        .await;
        let diagnostics = AccessPointDiagnostics::new(fake.client.clone(), path(STATION_PATH))
            .await
            .unwrap();

        let diagnostics = diagnostics.get().await.unwrap();

        assert_eq!(
            diagnostics,
            [HashMap::from([
                ("Address".to_string(), "\"aa:bb:cc:dd:ee:ff\"".to_string()),
                ("RSSI".to_string(), "int16 -50".to_string()),
            ])]
        );
    }
}
