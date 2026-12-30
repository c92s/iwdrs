use strum::EnumMessage;
use thiserror::Error;

pub mod access_point;
pub mod agent;
pub mod network;
pub mod station;

pub type Result<T, E> = std::result::Result<T, IWDError<E>>;

#[derive(Debug, Error)]
pub enum IWDError<T: std::str::FromStr + std::error::Error> {
    #[error("IWD Error: {0}")]
    OperationError(T),
    #[error("Dbus error when executing IWD operation: {0}")]
    ZbusError(zbus::Error),
}

impl<T: std::str::FromStr<Err = strum::ParseError> + std::error::Error + EnumMessage>
    From<zbus::Error> for IWDError<T>
{
    fn from(value: zbus::Error) -> Self {
        let zbus::Error::MethodError(error_name, _error_description, _) = &value else {
            return Self::ZbusError(value);
        };
        match T::from_str(error_name.as_str()) {
            Ok(error) => {
                debug_assert!(
                    _error_description
                        .as_ref()
                        .is_some_and(|err| err.as_str() == error.get_detailed_message().unwrap())
                );

                Self::OperationError(error)
            }
            Err(_) => Self::ZbusError(value),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::{fmt::Debug, str::FromStr};

    use rstest::rstest;
    use strum::EnumMessage;
    use zbus::Message;

    use super::{
        IWDError,
        access_point::{
            AccessPointStartError, AccessPointStopError, ScanError as AccessPointScanError,
            StartProfileError,
        },
        network::ConnectError,
        station::{DisconnectError, ScanError, StationDiagnosticsError},
    };

    /// Builds the `zbus::Error` that a proxy returns when iwd replies to a method call with an error.
    fn method_error(name: &str, description: &str) -> zbus::Error {
        let call = Message::method_call("/net/connman/iwd/0/3", "Scan")
            .destination("net.connman.iwd")
            .build(&())
            .unwrap();
        let reply = Message::error(&call.header(), name)
            .build(&(description,))
            .unwrap();
        zbus::Error::from(reply)
    }

    fn assert_operation_error<T>(name: &str, description: &str, expected: &str)
    where
        T: FromStr<Err = strum::ParseError> + std::error::Error + EnumMessage + Debug,
    {
        let error = IWDError::<T>::from(method_error(name, description));

        let IWDError::OperationError(error) = error else {
            panic!("expected an OperationError, got {error:?}");
        };
        assert_eq!(format!("{error:?}"), expected);
        assert_eq!(error.to_string(), description);
    }

    #[rstest]
    #[case("net.connman.iwd.Busy", "Operation already in progress", "Busy")]
    #[case("net.connman.iwd.InProgress", "Operation already in progress", "Busy")]
    #[case("net.connman.iwd.Failed", "Operation failed", "Failed")]
    fn station_scan_error(#[case] name: &str, #[case] description: &str, #[case] expected: &str) {
        assert_operation_error::<ScanError>(name, description, expected);
    }

    #[rstest]
    #[case("net.connman.iwd.Busy", "Operation already in progress", "Busy")]
    #[case("net.connman.iwd.Failed", "Operation failed", "Failed")]
    #[case("net.connman.iwd.NotConnected", "Not connected", "NotConnected")]
    fn disconnect_error(#[case] name: &str, #[case] description: &str, #[case] expected: &str) {
        assert_operation_error::<DisconnectError>(name, description, expected);
    }

    #[rstest]
    #[case("net.connman.iwd.Busy", "Operation already in progress", "Busy")]
    #[case("net.connman.iwd.Failed", "Operation failed", "Failed")]
    #[case("net.connman.iwd.NotConnected", "Not connected", "NotConnected")]
    fn station_diagnostics_error(
        #[case] name: &str,
        #[case] description: &str,
        #[case] expected: &str,
    ) {
        assert_operation_error::<StationDiagnosticsError>(name, description, expected);
    }

    #[rstest]
    #[case("net.connman.iwd.Aborted", "Operation aborted", "Aborted")]
    #[case("net.connman.iwd.Busy", "Operation already in progress", "Busy")]
    #[case("net.connman.iwd.Failed", "Operation failed", "Failed")]
    #[case("net.connman.iwd.NoAgent", "No Agent registered", "NoAgent")]
    #[case(
        "net.connman.iwd.NotSupported",
        "Operation not supported",
        "NotSupported"
    )]
    #[case(
        "net.connman.iwd.InProgress",
        "Operation already in progress",
        "InProgress"
    )]
    #[case("net.connman.iwd.NotConfigured", "Not configured", "NotConfigured")]
    #[case(
        "net.connman.iwd.InvalidFormat",
        "Argument format is invalid",
        "InvalidFormat"
    )]
    fn connect_error(#[case] name: &str, #[case] description: &str, #[case] expected: &str) {
        assert_operation_error::<ConnectError>(name, description, expected);
    }

    #[rstest]
    #[case("net.connman.iwd.Failed", "Operation failed", "Failed")]
    #[case(
        "net.connman.iwd.InvalidArguments",
        "Argument type is wrong",
        "InvalidArguments"
    )]
    #[case(
        "net.connman.iwd.AlreadyExists",
        "Object already exists",
        "AlreadyExists"
    )]
    fn access_point_start_error(
        #[case] name: &str,
        #[case] description: &str,
        #[case] expected: &str,
    ) {
        assert_operation_error::<AccessPointStartError>(name, description, expected);
    }

    #[rstest]
    #[case("net.connman.iwd.Busy", "Operation already in progress", "Busy")]
    #[case("net.connman.iwd.Failed", "Operation failed", "Failed")]
    #[case(
        "net.connman.iwd.InvalidArguments",
        "Argument type is wrong",
        "InvalidArguments"
    )]
    fn access_point_stop_error(
        #[case] name: &str,
        #[case] description: &str,
        #[case] expected: &str,
    ) {
        assert_operation_error::<AccessPointStopError>(name, description, expected);
    }

    #[rstest]
    #[case("net.connman.iwd.Busy", "Operation already in progress", "Busy")]
    #[case("net.connman.iwd.Failed", "Operation failed", "Failed")]
    #[case(
        "net.connman.iwd.InvalidArguments",
        "Argument type is wrong",
        "InvalidArguments"
    )]
    #[case(
        "net.connman.iwd.AlreadyExists",
        "Object already exists",
        "AlreadyExists"
    )]
    #[case("net.connman.iwd.NotFound", "Object not found", "NotFound")]
    fn start_profile_error(#[case] name: &str, #[case] description: &str, #[case] expected: &str) {
        assert_operation_error::<StartProfileError>(name, description, expected);
    }

    #[rstest]
    #[case(
        "net.connman.iwd.NotAvailable",
        "Operation not available",
        "NotAvailable"
    )]
    #[case(
        "net.connman.iwd.NotSupported",
        "Operation not supported",
        "NotSupported"
    )]
    #[case("net.connman.iwd.Busy", "Operation already in progress", "Busy")]
    #[case("net.connman.iwd.Failed", "Operation failed", "Failed")]
    fn access_point_scan_error(
        #[case] name: &str,
        #[case] description: &str,
        #[case] expected: &str,
    ) {
        assert_operation_error::<AccessPointScanError>(name, description, expected);
    }

    #[rstest]
    #[case::not_an_iwd_error("net.connman.iwd.NotFound", "Object not found")]
    #[case::not_valid_for_this_operation("net.connman.iwd.Busy", "Operation already in progress")]
    #[case::other_service("org.example.Error", "Something else")]
    fn unknown_method_error_stays_zbus_error(#[case] name: &str, #[case] description: &str) {
        let error = IWDError::<AccessPointStartError>::from(method_error(name, description));

        assert!(matches!(
            error,
            IWDError::ZbusError(zbus::Error::MethodError(..))
        ));
    }

    #[test]
    fn non_method_error_stays_zbus_error() {
        let error = IWDError::<ScanError>::from(zbus::Error::InvalidReply);

        assert!(matches!(
            error,
            IWDError::ZbusError(zbus::Error::InvalidReply)
        ));
    }
}
