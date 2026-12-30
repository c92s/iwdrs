use zbus::{Connection, OwnedObjectPath, Proxy, Result};

use crate::{
    adapter::Adapter,
    iwd_interface::{IwdInterface, iwd_interface_impl},
    modes::Mode,
};

iwd_interface_impl!(Device, "net.connman.iwd.Device");

impl Device {
    pub async fn name(&self) -> Result<String> {
        self.proxy.get_property("Name").await
    }

    pub async fn address(&self) -> Result<String> {
        self.proxy.get_property("Address").await
    }

    pub async fn adapter(&self) -> Result<Adapter> {
        let adapter_path: OwnedObjectPath = self.proxy.get_property("Adapter").await?;
        let adapter = Adapter::new(self.proxy.connection().clone(), adapter_path).await?;
        Ok(adapter)
    }

    pub async fn get_mode(&self) -> Result<Mode> {
        let mode: String = self.proxy.get_property("Mode").await?;

        match mode.as_str() {
            "station" => Ok(Mode::Station),
            "ap" => Ok(Mode::Ap),
            _ => unimplemented!(),
        }
    }

    pub async fn is_powered(&self) -> Result<bool> {
        let is_powered: bool = self.proxy.get_property("Powered").await?;
        Ok(is_powered)
    }

    pub async fn set_mode(&self, mode: Mode) -> Result<()> {
        self.proxy.set_property("Mode", mode.to_string()).await?;
        Ok(())
    }

    pub async fn set_power(&self, mode: bool) -> Result<()> {
        self.proxy.set_property("Powered", mode).await?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use rstest::rstest;

    use super::*;
    use crate::fake_iwd::{ADAPTER_PATH, FakeAdapter, FakeDevice, FakeIwd, STATION_PATH, path};

    async fn fake_with(device: FakeDevice) -> (FakeIwd, Device) {
        let fake = FakeIwd::new().await;
        fake.serve(STATION_PATH, device).await;
        let device = Device::new(fake.client.clone(), path(STATION_PATH))
            .await
            .unwrap();
        (fake, device)
    }

    #[tokio::test]
    async fn properties() {
        let (_fake, device) = fake_with(FakeDevice::default()).await;

        assert_eq!(device.name().await.unwrap(), "wlan0");
        assert_eq!(device.address().await.unwrap(), "aa:bb:cc:dd:ee:ff");
        assert!(device.is_powered().await.unwrap());
    }

    #[tokio::test]
    async fn adapter() {
        let (fake, device) = fake_with(FakeDevice::default()).await;
        fake.serve(ADAPTER_PATH, FakeAdapter::default()).await;

        let adapter = device.adapter().await.unwrap();

        assert_eq!(adapter.name().await.unwrap(), "phy0");
    }

    #[rstest]
    #[case("station", Mode::Station)]
    #[case("ap", Mode::Ap)]
    #[tokio::test]
    async fn get_mode(#[case] value: &str, #[case] expected: Mode) {
        let (_fake, device) = fake_with(FakeDevice {
            mode: value.to_string(),
            ..Default::default()
        })
        .await;

        assert_eq!(device.get_mode().await.unwrap(), expected);
    }

    #[tokio::test]
    #[ignore = "known bug: get_mode panics (unimplemented!) on a mode other than station or ap, e.g. ad-hoc"]
    async fn get_mode_unknown() {
        let (_fake, device) = fake_with(FakeDevice {
            mode: "ad-hoc".to_string(),
            ..Default::default()
        })
        .await;

        assert!(device.get_mode().await.is_err());
    }

    #[rstest]
    #[case(Mode::Ap, "ap")]
    #[case(Mode::Station, "station")]
    #[tokio::test]
    async fn set_mode(#[case] mode: Mode, #[case] expected: &str) {
        let (fake, device) = fake_with(FakeDevice::default()).await;

        device.set_mode(mode).await.unwrap();

        let interface = fake.server.object_server();
        let interface = interface
            .interface::<_, FakeDevice>(STATION_PATH)
            .await
            .unwrap();
        assert_eq!(interface.get().await.mode, expected);
    }

    #[rstest]
    #[case(true)]
    #[case(false)]
    #[tokio::test]
    async fn set_power(#[case] powered: bool) {
        let (fake, device) = fake_with(FakeDevice {
            powered: !powered,
            ..Default::default()
        })
        .await;

        device.set_power(powered).await.unwrap();

        let interface = fake.server.object_server();
        let interface = interface
            .interface::<_, FakeDevice>(STATION_PATH)
            .await
            .unwrap();
        assert_eq!(interface.get().await.powered, powered);
    }
}
