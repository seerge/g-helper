//! Windows WMI implementation for the upstream `DeviceSetWmi` and event query.
//!
//! `DEVS` is reachable only through `crate::set_battery_charge_limit_wmi`: the
//! transport trait is private to this crate, so no caller can pick a device.
//!
//! The COM apartment is owned by `WindowsWmi`. A value and its event
//! subscription must stay on the thread that created them because WMI COM
//! proxies are apartment-bound.

use windows::Win32::Foundation::RPC_E_CHANGED_MODE;
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx,
    CoInitializeSecurity, CoSetProxyBlanket, CoUninitialize, EOAC_NONE, RPC_C_AUTHN_LEVEL_DEFAULT,
    RPC_C_IMP_LEVEL_IMPERSONATE,
};
use windows::Win32::System::Rpc::{RPC_C_AUTHN_WINNT, RPC_C_AUTHZ_NONE};
use windows::Win32::System::Variant::{VARIANT, VT_BSTR, VT_I4, VT_UI4, VariantClear};
use windows::Win32::System::Wmi::{
    IEnumWbemClassObject, IWbemClassObject, IWbemLocator, IWbemServices, WBEM_FLAG_FORWARD_ONLY,
    WBEM_FLAG_RETURN_IMMEDIATELY, WBEM_FLAG_RETURN_WBEM_COMPLETE, WBEM_INFINITE,
};
use windows::core::{BSTR, GUID, PCWSTR};

use crate::executor::WmiTransport;
use crate::{AcpiError, WMI_EVENT_QUERY, WmiDevsRequest};

const CLSID_WBEM_LOCATOR: GUID = GUID::from_u128(0x4590_f811_1d3a_11d0_891f_00aa_004b_2e24);
const WMI_NAMESPACE: &str = r"ROOT\WMI";
const WMI_CLASS: &str = "AsusAtkWmi_WMNB";
const WMI_CLASS_QUERY: &str = "SELECT * FROM AsusAtkWmi_WMNB";
const WMI_METHOD: &str = "DEVS";

struct ComApartment;

impl ComApartment {
    fn initialize() -> Result<Self, AcpiError> {
        let result = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        if result == RPC_E_CHANGED_MODE {
            return Err(AcpiError::DriverUnavailable(
                "WMI thread is already initialized with an incompatible COM apartment".to_owned(),
            ));
        }
        result.ok().map_err(|error| {
            AcpiError::DriverUnavailable(format!("WMI COM initialization: {error}"))
        })?;

        // WMI calls can be made with the process default security. The call
        // may return RPC_E_TOO_LATE when another component initialized COM
        // security first, which is safe to keep using.
        let _ = unsafe {
            CoInitializeSecurity(
                None,
                -1,
                None,
                None,
                RPC_C_AUTHN_LEVEL_DEFAULT,
                RPC_C_IMP_LEVEL_IMPERSONATE,
                None,
                EOAC_NONE,
                None,
            )
        };

        Ok(Self)
    }
}

impl Drop for ComApartment {
    fn drop(&mut self) {
        unsafe { CoUninitialize() }
    }
}

/// A connected `root\\wmi` service used for real WMI `DEVS` calls.
pub struct WindowsWmi {
    services: IWbemServices,
    // Fields drop in declaration order: the COM guard stays last so that
    // `CoUninitialize` runs after the interfaces are released.
    _com: ComApartment,
}

impl WindowsWmi {
    pub fn connect() -> Result<Self, AcpiError> {
        let com = ComApartment::initialize()?;
        let locator: IWbemLocator = unsafe {
            CoCreateInstance(&CLSID_WBEM_LOCATOR, None, CLSCTX_INPROC_SERVER)
                .map_err(|error| AcpiError::DriverUnavailable(format!("WMI locator: {error}")))?
        };
        let namespace = BSTR::from(WMI_NAMESPACE);
        let services = unsafe {
            locator
                .ConnectServer(
                    &namespace,
                    &BSTR::new(),
                    &BSTR::new(),
                    &BSTR::new(),
                    0,
                    &BSTR::new(),
                    None,
                )
                .map_err(|error| AcpiError::DriverUnavailable(format!("WMI root\\wmi: {error}")))?
        };
        unsafe {
            CoSetProxyBlanket(
                &services,
                RPC_C_AUTHN_WINNT,
                RPC_C_AUTHZ_NONE,
                PCWSTR::null(),
                RPC_C_AUTHN_LEVEL_DEFAULT,
                RPC_C_IMP_LEVEL_IMPERSONATE,
                None,
                EOAC_NONE,
            )
            .map_err(|error| {
                AcpiError::DriverUnavailable(format!("WMI proxy security: {error}"))
            })?;
        }

        // `AsusAtkWmi_WMNB` is looked up only for `DEVS`: Windows denies it to a
        // normal user, who may still subscribe to the events.
        Ok(Self {
            services,
            _com: com,
        })
    }

    /// Port of `SubscribeToEvents`. The caller polls the returned subscription
    /// from the same thread instead of hiding a callback thread inside the
    /// library.
    pub fn subscribe_to_events(&self) -> Result<WindowsWmiEvents<'_>, AcpiError> {
        let language = BSTR::from("WQL");
        let query = BSTR::from(WMI_EVENT_QUERY);
        let enumerator = unsafe {
            self.services
                .ExecNotificationQuery(
                    &language,
                    &query,
                    // Both flags are required; one alone is an invalid parameter.
                    WBEM_FLAG_RETURN_IMMEDIATELY | WBEM_FLAG_FORWARD_ONLY,
                    None,
                )
                .map_err(|error| {
                    AcpiError::DriverUnavailable(format!("WMI event query: {error}"))
                })?
        };
        Ok(WindowsWmiEvents {
            enumerator,
            _owner: self,
        })
    }
}

impl WmiTransport for WindowsWmi {
    fn device_set_wmi(&mut self, request: &WmiDevsRequest) -> Result<i32, AcpiError> {
        let input = variant_u32(request.device_id.raw());
        let status = variant_u32(request.status);
        let object_path = find_wmi_object(&self.services)?;

        // `GetMethod` works only on a class definition, not on the instance, so
        // .NET's `GetMethodParameters` fetches the class as well.
        let mut class = None;
        unsafe {
            self.services
                .GetObject(
                    &BSTR::from(WMI_CLASS),
                    WBEM_FLAG_RETURN_WBEM_COMPLETE,
                    None,
                    Some(&mut class),
                    None,
                )
                .map_err(|error| AcpiError::DriverUnavailable(format!("WMI class: {error}")))?;
        }
        let class = class.ok_or_else(|| {
            AcpiError::DriverUnavailable("WMI returned no class definition".to_owned())
        })?;
        let mut input_signature = None;
        unsafe {
            class
                .GetMethod(
                    &BSTR::from(WMI_METHOD),
                    0,
                    &mut input_signature,
                    std::ptr::null_mut(),
                )
                .map_err(|error| {
                    AcpiError::DriverUnavailable(format!("WMI DEVS parameters: {error}"))
                })?;
        }
        let parameters = input_signature.ok_or_else(|| {
            AcpiError::DriverUnavailable("WMI DEVS returned no input signature".to_owned())
        })?;
        let instance = unsafe {
            parameters.SpawnInstance(0).map_err(|error| {
                AcpiError::DriverUnavailable(format!("WMI DEVS instance: {error}"))
            })?
        };
        unsafe {
            instance
                .Put(&BSTR::from("Device_ID"), 0, &input, 0)
                .map_err(|error| AcpiError::DriverUnavailable(format!("WMI Device_ID: {error}")))?;
            instance
                .Put(&BSTR::from("Control_status"), 0, &status, 0)
                .map_err(|error| {
                    AcpiError::DriverUnavailable(format!("WMI Control_status: {error}"))
                })?;
        }

        let mut output = None;
        unsafe {
            self.services
                .ExecMethod(
                    &object_path,
                    &BSTR::from(WMI_METHOD),
                    WBEM_FLAG_RETURN_WBEM_COMPLETE,
                    None,
                    &instance,
                    Some(&mut output),
                    None,
                )
                .map_err(|error| {
                    AcpiError::DriverUnavailable(format!("WMI DEVS invoke: {error}"))
                })?;
        }
        let output = output.ok_or_else(|| {
            AcpiError::DriverUnavailable("WMI DEVS returned no output object".to_owned())
        })?;
        let mut result = VARIANT::default();
        unsafe {
            output
                .Get(&BSTR::from("result"), 0, &mut result, None, None)
                .map_err(|error| {
                    AcpiError::DriverUnavailable(format!("WMI DEVS result: {error}"))
                })?;
        }
        let value = variant_i32(&mut result).ok_or_else(|| {
            AcpiError::DriverUnavailable(
                "WMI DEVS result had an unsupported VARIANT type".to_owned(),
            )
        })?;
        Ok(value)
    }
}

/// A same-thread polling view of `AsusAtkWmiEvent`.
pub struct WindowsWmiEvents<'a> {
    enumerator: IEnumWbemClassObject,
    _owner: &'a WindowsWmi,
}

impl WindowsWmiEvents<'_> {
    pub fn poll(&mut self, timeout_ms: i32) -> Result<Option<WmiEvent>, AcpiError> {
        let mut objects = [None];
        let mut returned = 0;
        let result = unsafe {
            self.enumerator
                .Next(timeout_ms, &mut objects, &mut returned)
        };
        if returned == 0 {
            return Ok(None);
        }
        result
            .ok()
            .map_err(|error| AcpiError::DriverUnavailable(format!("WMI event poll: {error}")))?;
        Ok(objects[0].take().map(|object| WmiEvent { object }))
    }

    pub fn poll_infinite(&mut self) -> Result<WmiEvent, AcpiError> {
        self.poll(WBEM_INFINITE)?.ok_or_else(|| {
            AcpiError::DriverUnavailable("WMI event poll returned no object".to_owned())
        })
    }
}

pub struct WmiEvent {
    object: IWbemClassObject,
}

impl WmiEvent {
    pub fn object(&self) -> &IWbemClassObject {
        &self.object
    }

    /// `EventID`; `None` when the event carries no such number.
    pub fn id(&self) -> Option<i32> {
        let mut value = VARIANT::default();
        unsafe {
            self.object
                .Get(&BSTR::from("EventID"), 0, &mut value, None, None)
                .ok()?;
        }
        variant_i32(&mut value)
    }
}

/// Path of the first `AsusAtkWmi_WMNB` instance.
fn find_wmi_object(services: &IWbemServices) -> Result<BSTR, AcpiError> {
    let language = BSTR::from("WQL");
    let query = BSTR::from(WMI_CLASS_QUERY);
    let enumerator = unsafe {
        services
            .ExecQuery(
                &language,
                &query,
                WBEM_FLAG_RETURN_IMMEDIATELY | WBEM_FLAG_FORWARD_ONLY,
                None,
            )
            .map_err(|error| AcpiError::DriverUnavailable(format!("WMI class query: {error}")))?
    };
    let mut objects = [None];
    let mut returned = 0;
    let result = unsafe { enumerator.Next(WBEM_INFINITE, &mut objects, &mut returned) };
    if returned == 0 {
        return Err(AcpiError::DriverUnavailable(
            "WMI AsusAtkWmi_WMNB class is unavailable".to_owned(),
        ));
    }
    result
        .ok()
        .map_err(|error| AcpiError::DriverUnavailable(format!("WMI class enumeration: {error}")))?;
    let object = objects[0].take().ok_or_else(|| {
        AcpiError::DriverUnavailable("WMI class query returned no object".to_owned())
    })?;
    let mut path = VARIANT::default();
    unsafe {
        object
            .Get(&BSTR::from("__PATH"), 0, &mut path, None, None)
            .map_err(|error| AcpiError::DriverUnavailable(format!("WMI object path: {error}")))?;
    }
    variant_bstr_copy(&mut path)
        .ok_or_else(|| AcpiError::DriverUnavailable("WMI object path was not a BSTR".to_owned()))
}

/// Automation has no unsigned 32-bit form of `CIM_UINT32`; WMI and .NET carry it
/// as `VT_I4` with the same bits.
fn variant_u32(value: u32) -> VARIANT {
    let mut variant = VARIANT::default();
    unsafe {
        let inner = &mut *variant.Anonymous.Anonymous;
        inner.vt = VT_I4;
        inner.Anonymous.lVal = value as i32;
    }
    variant
}

fn variant_i32(value: &mut VARIANT) -> Option<i32> {
    let result = unsafe {
        let inner = &*value.Anonymous.Anonymous;
        match inner.vt {
            VT_I4 => Some(inner.Anonymous.lVal),
            VT_UI4 => Some(inner.Anonymous.ulVal as i32),
            _ => None,
        }
    };
    unsafe {
        let _ = VariantClear(value);
    }
    result
}

fn variant_bstr_copy(value: &mut VARIANT) -> Option<BSTR> {
    let result = unsafe {
        let inner = &*value.Anonymous.Anonymous;
        if inner.vt != VT_BSTR {
            None
        } else {
            let borrowed = &*inner.Anonymous.bstrVal;
            Some(BSTR::from_wide(borrowed))
        }
    };
    unsafe {
        let _ = VariantClear(value);
    }
    result
}
