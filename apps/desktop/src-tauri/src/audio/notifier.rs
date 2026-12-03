#[derive(Debug, Clone)]
pub enum DeviceWatchEvent {
    DeviceStateChanged {
        device_id: String,
        is_active: bool,
    },
    DefaultDeviceChanged {
        is_output: bool,
        new_device_id: Option<String>,
    },
    PropertyChanged {
        device_id: String,
    },
}

#[cfg(windows)]
pub mod win {
    use crossbeam_channel::Sender;
    use windows::core::{implement, Result as WinResult, PCWSTR};
    use windows::Win32::Media::Audio::{
        eCapture, eConsole, eRender, EDataFlow, ERole, IMMDeviceEnumerator, IMMNotificationClient,
        IMMNotificationClient_Impl, DEVICE_STATE, DEVICE_STATE_ACTIVE,
    };
    use windows::Win32::UI::Shell::PropertiesSystem::PROPERTYKEY;

    use super::DeviceWatchEvent;

    #[implement(IMMNotificationClient)]
    pub struct MeetMindNotificationClient {
        tx: Sender<DeviceWatchEvent>,
    }

    impl MeetMindNotificationClient {
        pub fn new(tx: Sender<DeviceWatchEvent>) -> Self {
            Self { tx }
        }
    }

    impl IMMNotificationClient_Impl for MeetMindNotificationClient_Impl {
        fn OnDeviceStateChanged(
            &self,
            pwstrdeviceid: &PCWSTR,
            dwnewstate: DEVICE_STATE,
        ) -> WinResult<()> {
            let device_id = unsafe { pwstrdeviceid.to_string() }.unwrap_or_default();
            let is_active = dwnewstate == DEVICE_STATE_ACTIVE;
            let _ = self.tx.try_send(DeviceWatchEvent::DeviceStateChanged {
                device_id,
                is_active,
            });
            Ok(())
        }

        fn OnDeviceAdded(&self, _pwstrdeviceid: &PCWSTR) -> WinResult<()> {
            Ok(())
        }

        fn OnDeviceRemoved(&self, pwstrdeviceid: &PCWSTR) -> WinResult<()> {
            let device_id = unsafe { pwstrdeviceid.to_string() }.unwrap_or_default();
            let _ = self.tx.try_send(DeviceWatchEvent::DeviceStateChanged {
                device_id,
                is_active: false,
            });
            Ok(())
        }

        fn OnDefaultDeviceChanged(
            &self,
            flow: EDataFlow,
            role: ERole,
            pwstrdefaultdeviceid: &PCWSTR,
        ) -> WinResult<()> {
            if role != eConsole {
                return Ok(());
            }
            let is_output = if flow == eRender {
                true
            } else if flow == eCapture {
                false
            } else {
                return Ok(());
            };
            let new_device_id = if pwstrdefaultdeviceid.is_null() {
                None
            } else {
                unsafe { pwstrdefaultdeviceid.to_string() }
                    .ok()
                    .filter(|s| !s.is_empty())
            };
            let _ = self.tx.try_send(DeviceWatchEvent::DefaultDeviceChanged {
                is_output,
                new_device_id,
            });
            Ok(())
        }

        fn OnPropertyValueChanged(
            &self,
            pwstrdeviceid: &PCWSTR,
            _key: &PROPERTYKEY,
        ) -> WinResult<()> {
            let device_id = unsafe { pwstrdeviceid.to_string() }.unwrap_or_default();
            let _ = self
                .tx
                .try_send(DeviceWatchEvent::PropertyChanged { device_id });
            Ok(())
        }
    }

    pub struct NotificationRegistration {
        enumerator: IMMDeviceEnumerator,
        client: IMMNotificationClient,
    }

    impl NotificationRegistration {
        pub fn register(
            enumerator: IMMDeviceEnumerator,
            tx: Sender<DeviceWatchEvent>,
        ) -> WinResult<Self> {
            let client: IMMNotificationClient = MeetMindNotificationClient::new(tx).into();
            unsafe {
                enumerator.RegisterEndpointNotificationCallback(&client)?;
            }
            Ok(Self { enumerator, client })
        }
    }

    impl Drop for NotificationRegistration {
        fn drop(&mut self) {
            unsafe {
                let _ = self
                    .enumerator
                    .UnregisterEndpointNotificationCallback(&self.client);
            }
        }
    }
}
