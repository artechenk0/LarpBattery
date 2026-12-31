//! Combine live Bluetooth association endpoints with PnP battery properties.
//! A paired device or a cached PnP node alone is not evidence of a live link.
use super::{Emit, Event, Message, Request, Update};
use crate::{
    app::Probe,
    sources::{bluetooth_kind, BatteryProperties, BluetoothCache},
};
use batteryshow_core::devices::{Identity, Observation, Transport, RESCAN};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::mpsc::{self, Receiver, Sender},
    time::{Duration, Instant},
};
use windows::{
    core::{Array, Interface, Result, GUID, HSTRING, PCWSTR},
    Devices::{
        Bluetooth::{BluetoothDevice, BluetoothLEDevice},
        Enumeration::*,
    },
    Foundation::{IPropertyValue, TypedEventHandler},
    Win32::{
        Devices::{DeviceAndDriverInstallation::*, Properties::*},
        Foundation::{DEVPROPKEY, ERROR_NO_MORE_ITEMS},
        System::WinRT::{RoInitialize, RoUninitialize, RO_INIT_MULTITHREADED},
    },
};
use windows_collections::IIterable;

const CONTAINER: &str = "System.Devices.Aep.ContainerId";
const CONNECTED: &str = "System.Devices.Aep.IsConnected";
const CATEGORY: &str = "System.Devices.Aep.Category";
const BATTERY: DEVPROPKEY = DEVPROPKEY {
    fmtid: GUID::from_u128(0x104ea319_6ee2_4701_bd47_8ddbf425bbe5),
    pid: 2,
};
const BATTERY_LIFE: DEVPROPKEY = DEVPROPKEY {
    fmtid: GUID::from_u128(0x49cd1f76_5626_4b17_a4e8_18b4aa1a2213),
    pid: 10,
};
const BATTERY_AND_CHARGE: DEVPROPKEY = DEVPROPKEY {
    fmtid: BATTERY_LIFE.fmtid,
    pid: 22,
};

#[derive(Default)]
struct Endpoint {
    name: String,
    connected: Option<bool>,
    categories: String,
    battery: BatteryProperties,
}

fn properties() -> IIterable<HSTRING> {
    vec![
        HSTRING::from(CONTAINER),
        HSTRING::from(CONNECTED),
        HSTRING::from(CATEGORY),
        HSTRING::from("System.Devices.BatteryPlusCharging"),
        HSTRING::from("System.Devices.BatteryLife"),
    ]
    .into()
}

fn endpoints(filter: &HSTRING, devices: &mut BTreeMap<u128, Endpoint>) -> Result<()> {
    let list = DeviceInformation::FindAllAsyncWithKindAqsFilterAndAdditionalProperties(
        filter,
        &properties(),
        DeviceInformationKind::AssociationEndpoint,
    )?
    .join()?;
    for index in 0..list.Size()? {
        let item = list.GetAt(index)?;
        let bag = item.Properties()?;
        let get = |key: &str| bag.Lookup(&HSTRING::from(key))?.cast::<IPropertyValue>();
        let Ok(container) = get(CONTAINER).and_then(|v| v.GetGuid()) else {
            continue;
        };
        if container == GUID::zeroed() {
            continue;
        }
        let device = devices.entry(container.to_u128()).or_default();
        let link = get(CONNECTED).and_then(|v| v.GetBoolean()).ok();
        if link == Some(true) {
            if let Ok(value) = get("System.Devices.BatteryPlusCharging").and_then(|v| v.GetUInt8())
            {
                device.battery.combined(value);
            }
            if let Ok(value) = get("System.Devices.BatteryLife").and_then(|v| v.GetUInt8()) {
                device.battery.level(value);
            }
        }
        if link == Some(true) || device.name.is_empty() {
            device.name = item.Name().map(|name| name.to_string()).unwrap_or_default();
        }
        // Classic and LE can be separate endpoints of the same physical device.
        if device.connected != Some(true) {
            device.connected = link.or(device.connected);
        }
        let mut categories = Array::new();
        if get(CATEGORY)
            .and_then(|v| v.GetStringArray(&mut categories))
            .is_ok()
        {
            for category in categories.as_slice() {
                device.categories.push(' ');
                device.categories.push_str(&category.to_string());
            }
        }
    }
    Ok(())
}

struct Nodes(HDEVINFO);

impl Drop for Nodes {
    fn drop(&mut self) {
        // SAFETY: the set is owned by Nodes and no SP_DEVINFO_DATA escapes it.
        unsafe {
            let _ = SetupDiDestroyDeviceInfoList(self.0);
        }
    }
}

impl Nodes {
    fn read<const N: usize>(
        &self,
        device: &SP_DEVINFO_DATA,
        key: &DEVPROPKEY,
        expected: DEVPROPTYPE,
    ) -> Option<([u8; N], usize)> {
        let mut ty = DEVPROPTYPE::default();
        let mut buf = [0; N];
        let mut size = 0u32;
        // SAFETY: device belongs to this live set. The API accepts a byte buffer,
        // reports its actual length and never retains these stack pointers.
        unsafe {
            SetupDiGetDevicePropertyW(
                self.0,
                device,
                key,
                &mut ty,
                Some(&mut buf),
                Some(&mut size),
                0,
            )
        }
        .ok()?;
        (ty == expected && size as usize <= N).then_some((buf, size as usize))
    }
}

fn battery_properties(devices: &mut BTreeMap<u128, Endpoint>) -> Result<()> {
    if devices.is_empty() {
        return Ok(());
    }
    // SAFETY: enumerate present devices without a class or enumerator filter.
    let set = Nodes(unsafe {
        SetupDiGetClassDevsW(None, PCWSTR::null(), None, DIGCF_ALLCLASSES | DIGCF_PRESENT)?
    });
    let mut index = 0;
    loop {
        let mut node = SP_DEVINFO_DATA {
            cbSize: size_of::<SP_DEVINFO_DATA>() as u32,
            ..Default::default()
        };
        // SAFETY: live set, initialized cbSize, writable struct scoped to this iteration.
        if let Err(error) = unsafe { SetupDiEnumDeviceInfo(set.0, index, &mut node) } {
            if error.code() == ERROR_NO_MORE_ITEMS.to_hresult() {
                break;
            }
            return Err(error);
        }
        index += 1;
        let Some((bytes, 16)) =
            set.read::<16>(&node, &DEVPKEY_Device_ContainerId, DEVPROP_TYPE_GUID)
        else {
            continue;
        };
        // SAFETY: GUID is repr(C), contains only integers and the property had
        // exactly 16 bytes. The byte array need not have GUID alignment.
        let id = unsafe { bytes.as_ptr().cast::<GUID>().read_unaligned() }.to_u128();
        let Some(device) = devices.get_mut(&id) else {
            continue;
        };
        for key in [&BATTERY, &BATTERY_LIFE] {
            if let Some(([level], 1)) = set.read::<1>(&node, key, DEVPROP_TYPE_BYTE) {
                device.battery.level(level);
            }
        }
        if let Some(([level], 1)) = set.read::<1>(&node, &BATTERY_AND_CHARGE, DEVPROP_TYPE_BYTE) {
            device.battery.combined(level);
        }
        if let Some((bytes, size)) =
            set.read::<256>(&node, &DEVPKEY_Device_Class, DEVPROP_TYPE_STRING)
        {
            let units: Vec<_> = bytes[..size]
                .as_chunks::<2>()
                .0
                .iter()
                .map(|pair| u16::from_le_bytes(*pair))
                .take_while(|u| *u != 0)
                .collect();
            device.categories.push(' ');
            device
                .categories
                .push_str(&String::from_utf16_lossy(&units));
        }
    }
    Ok(())
}

struct Watcher(DeviceWatcher);
impl Drop for Watcher {
    fn drop(&mut self) {
        let _ = self.0.Stop();
    }
}

fn watch(
    filter: &HSTRING,
    kind: DeviceInformationKind,
    props: IIterable<HSTRING>,
    tx: &Sender<Message>,
) -> Result<Watcher> {
    let watcher = DeviceInformation::CreateWatcherWithKindAqsFilterAndAdditionalProperties(
        filter, &props, kind,
    )?;
    let send = tx.clone();
    watcher.Added(&TypedEventHandler::<DeviceWatcher, DeviceInformation>::new(
        move |_, _| {
            let _ = send.send(Message::Changed);
            Ok(())
        },
    ))?;
    let send = tx.clone();
    let update = TypedEventHandler::<DeviceWatcher, DeviceInformationUpdate>::new(move |_, _| {
        let _ = send.send(Message::Changed);
        Ok(())
    });
    watcher.Updated(&update)?;
    watcher.Removed(&update)?;
    watcher.Start()?;
    Ok(Watcher(watcher))
}

#[derive(Default)]
struct Known {
    devices: BTreeMap<String, (Identity, BluetoothCache)>,
}

impl Known {
    fn scan(
        &mut self,
        filters: &[HSTRING],
        now: Duration,
        selected: Option<&str>,
        emit: &Emit,
    ) -> Result<()> {
        let mut records = BTreeMap::new();
        let mut complete = true;
        for filter in filters {
            if let Err(error) = endpoints(filter, &mut records) {
                complete = false;
                emit(Event::Diagnostic(format!("Bluetooth enumeration: {error}")));
            }
        }
        battery_properties(&mut records)?;
        let mut seen = BTreeSet::new();
        for (container, item) in records {
            let id = format!("bluetooth:{container:032x}");
            if selected.is_some_and(|s| s != id) {
                continue;
            }
            let previous = self.devices.get(&id);
            let Some(kind) = bluetooth_kind(&item.name, &item.categories)
                .or_else(|| previous.map(|(d, _)| d.kind))
            else {
                continue;
            };
            if item.name.is_empty() && previous.is_none() {
                continue;
            }
            let name = if item.name.is_empty() {
                previous.map(|(d, _)| d.name.clone()).unwrap_or_default()
            } else {
                item.name
            };
            let identity = Identity {
                id: id.clone(),
                kind,
                name,
                transport: Transport::Bluetooth,
            };
            let (device, cache) = self
                .devices
                .entry(id.clone())
                .or_insert_with(|| (identity.clone(), BluetoothCache::default()));
            *device = identity;
            seen.insert(id);
            let data = cache.sample(item.connected, item.battery.sample(), now);
            let probe = (item.connected == Some(true)).then_some(Probe::Available);
            emit(Event::Device(Update {
                device: device.clone(),
                data,
                probe,
            }));
        }
        if complete {
            for (id, (device, cache)) in &mut self.devices {
                if !seen.contains(id) && selected.is_none_or(|s| s == id) {
                    cache.observe(Some(false), None, now);
                    emit(Event::Device(Update {
                        device: device.clone(),
                        data: Observation::Offline,
                        probe: None,
                    }));
                }
            }
        } else if let Some((device, _)) = selected.and_then(|id| self.devices.get(id)) {
            emit(Event::Device(Update {
                device: device.clone(),
                data: Observation::Deferred,
                probe: Some(Probe::Available),
            }));
        }
        Ok(())
    }
}

fn monitor(emit: &Emit, tx: Sender<Message>, rx: Receiver<Message>) -> Result<()> {
    let filters = [
        BluetoothDevice::GetDeviceSelectorFromPairingState(true)?,
        BluetoothLEDevice::GetDeviceSelectorFromPairingState(true)?,
    ];
    let mut watchers = Vec::new();
    for filter in &filters {
        match watch(
            filter,
            DeviceInformationKind::AssociationEndpoint,
            properties(),
            &tx,
        ) {
            Ok(watcher) => watchers.push(watcher),
            Err(error) => emit(Event::Diagnostic(format!(
                "Bluetooth connection watcher: {error}"
            ))),
        }
    }
    // PnP battery changes may precede the next minute scan.
    let battery: IIterable<HSTRING> = vec![
        HSTRING::from("{104EA319-6EE2-4701-BD47-8DDBF425BBE5} 2"),
        HSTRING::from("System.Devices.BatteryLife"),
        HSTRING::from("System.Devices.BatteryPlusCharging"),
    ]
    .into();
    match watch(
        &HSTRING::from("System.Devices.Present:=System.StructuredQueryType.Boolean#True"),
        DeviceInformationKind::Device,
        battery,
        &tx,
    ) {
        Ok(watcher) => watchers.push(watcher),
        Err(error) => emit(Event::Diagnostic(format!(
            "Bluetooth battery watcher: {error}"
        ))),
    }
    let mut known = Known::default();
    let start = Instant::now();
    let mut next = Duration::ZERO;
    let mut manual: Option<String> = None;
    loop {
        let now = start.elapsed();
        if now >= next || manual.is_some() {
            let all = now >= next;
            if all {
                next = now + RESCAN;
            }
            let selected = if all { None } else { manual.as_deref() };
            if let Err(error) = known.scan(&filters, now, selected, emit) {
                emit(Event::Diagnostic(format!("Bluetooth PnP scan: {error}")));
                if let Some((device, _)) = manual.as_ref().and_then(|id| known.devices.get(id)) {
                    emit(Event::Device(Update {
                        device: device.clone(),
                        data: Observation::Deferred,
                        probe: Some(Probe::Available),
                    }));
                }
            }
            manual = None;
            if let Some(due) = known
                .devices
                .values()
                .filter_map(|(_, cache)| cache.pending())
                .filter(|&deadline| deadline > now)
                .min()
            {
                next = next.min(due.max(start.elapsed() + Duration::from_millis(100)));
            }
        }
        match rx.recv_timeout(next.saturating_sub(start.elapsed())) {
            Ok(Message::Request(Request::Stop)) | Err(mpsc::RecvTimeoutError::Disconnected) => {
                return Ok(())
            }
            Ok(Message::Request(Request::Refresh(id))) => manual = Some(id),
            Ok(Message::Changed | Message::Request(Request::Scan)) => {
                next = next.min(start.elapsed() + Duration::from_millis(400));
            }
            _ => {}
        }
    }
}

pub(super) fn run(emit: Emit, tx: Sender<Message>, rx: Receiver<Message>) {
    // SAFETY: the worker owns the MTA. All WinRT projections and event
    // watchers are dropped by monitor before balancing initialization.
    let result = unsafe { RoInitialize(RO_INIT_MULTITHREADED) }.and_then(|_| {
        let result = monitor(&emit, tx, rx);
        // SAFETY: initialization succeeded on this thread, no thread switch.
        unsafe { RoUninitialize() };
        result
    });
    if let Err(error) = result {
        emit(Event::Error {
            title: "Bluetooth monitoring unavailable",
            detail: error.to_string(),
        });
    }
}
