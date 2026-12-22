//! Bluetooth LE transport for the LetraTag LT-200B (btleplug: BlueZ, CoreBluetooth, WinRT).

use crate::protocol::{self, PrintResult, PRINT_REPLY_UUID, PRINT_REQUEST_UUID, SERVICE_UUID};
use btleplug::api::{Central, CentralEvent, CentralState, Characteristic, Manager as _, Peripheral as _, ScanFilter, WriteType};
use btleplug::platform::{Adapter, Manager, Peripheral, PeripheralId};
use futures::channel::mpsc::Sender;
use futures::{SinkExt, Stream, StreamExt};
use std::time::Duration;
use tokio::sync::{Mutex, OnceCell};
use tokio::time::{sleep, timeout, Instant};

/// Attempts to open a link; BLE connections routinely fail once and then succeed.
const CONNECT_ATTEMPTS: usize = 3;
const CONNECT_TIMEOUT: Duration = Duration::from_secs(12);
const FIND_TIMEOUT: Duration = Duration::from_secs(8);
/// Limit for a single GATT operation, so a dead link can never hang the app.
const GATT_TIMEOUT: Duration = Duration::from_secs(10);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Device {
    /// Platform address (MAC on Linux/Windows, peripheral UUID on macOS).
    pub address: String,
    pub name: String,
    pub rssi: Option<i16>,
}

#[derive(Debug, Clone)]
pub enum PrintEvent {
    Connecting,
    Connected(Device),
    Progress { sent: usize, total: usize },
    Done(Result<PrintResult, String>),
}

impl Device {
    /// `LetraTag 200B · 1A2B` instead of the raw `Letratag DC5475…1A2B`.
    pub fn display_name(&self) -> String {
        display_name(&self.name)
    }
}

pub fn display_name(name: &str) -> String {
    match name.strip_prefix("Letratag ").and_then(|mac| mac.get(mac.len().saturating_sub(4)..)) {
        Some(id) if !id.is_empty() => format!("LetraTag 200B · {id}"),
        _ => name.to_owned(),
    }
}

struct Session {
    adapter: Adapter,
    /// Held while discovering: stopping one scan would silently end another.
    discovery: Mutex<()>,
    printer: Mutex<Option<Peripheral>>,
}

static SESSION: OnceCell<Session> = OnceCell::const_new();

async fn session() -> Result<&'static Session, String> {
    SESSION
        .get_or_try_init(|| async {
            let manager = Manager::new().await.map_err(|e| format!("Bluetooth is unavailable: {e}"))?;
            let adapter = manager
                .adapters()
                .await
                .map_err(|e| format!("Bluetooth is unavailable: {e}"))?
                .into_iter()
                .next()
                .ok_or("No Bluetooth adapter found. Is Bluetooth switched on?")?;
            Ok(Session { adapter, discovery: Mutex::new(()), printer: Mutex::new(None) })
        })
        .await
}

/// The session, once the Bluetooth radio is actually on.
async fn powered_session() -> Result<&'static Session, String> {
    let session = session().await?;
    if matches!(session.adapter.adapter_state().await, Ok(CentralState::PoweredOff)) {
        return Err("Bluetooth is switched off. Turn it on in your system settings and try again.".into());
    }
    Ok(session)
}

/// Runs one GATT operation with a time limit and a readable error.
async fn gatt<T>(what: &str, operation: impl Future<Output = btleplug::Result<T>>) -> Result<T, String> {
    timeout(GATT_TIMEOUT, operation)
        .await
        .map_err(|_| format!("{what} timed out."))?
        .map_err(|e| format!("{what} failed: {e}"))
}

fn address_of(p: &Peripheral) -> String {
    if cfg!(target_os = "macos") { p.id().to_string() } else { p.address().to_string() }
}

/// LetraTags advertise as `Letratag <MAC without colons>`; off macOS the suffix
/// must match the address, which filters out look-alike devices.
async fn as_printer(p: &Peripheral, ensure_mac: bool) -> Option<Device> {
    let props = p.properties().await.ok().flatten()?;
    let name = props.local_name.unwrap_or_default();
    let address = address_of(p);
    let mut ok = name.starts_with("Letratag");
    if !cfg!(target_os = "macos") {
        ok &= name.ends_with(&address.replace(':', ""));
        ok &= !ensure_mac || protocol::is_espressif(&address);
    }
    ok.then_some(Device { address, name, rssi: props.rssi })
}

/// Scans for printers until `max_wait` passes or (after a short grace period) one is found.
pub async fn scan(max_wait: Duration, ensure_mac: bool) -> Result<Vec<Device>, String> {
    let session = powered_session().await?;
    let _discovery = session.discovery.lock().await;
    let adapter = &session.adapter;
    adapter
        .start_scan(ScanFilter { services: vec![SERVICE_UUID] })
        .await
        .map_err(|e| format!("Could not start scanning: {e}"))?;
    let started = Instant::now();
    let mut found = Vec::new();
    while started.elapsed() < max_wait {
        sleep(Duration::from_millis(500)).await;
        found.clear();
        for p in adapter.peripherals().await.unwrap_or_default() {
            if let Some(device) = as_printer(&p, ensure_mac).await {
                found.push(device);
            }
        }
        if !found.is_empty() && started.elapsed() >= Duration::from_secs(2) {
            break;
        }
    }
    let _ = adapter.stop_scan().await;
    found.sort_by_key(|d| std::cmp::Reverse(d.rssi.unwrap_or(i16::MIN)));
    Ok(found)
}

/// The device an advertisement-related event is about.
fn seen(event: CentralEvent) -> Option<PeripheralId> {
    match event {
        CentralEvent::DeviceDiscovered(id)
        | CentralEvent::DeviceUpdated(id)
        | CentralEvent::RssiUpdate { id, .. }
        | CentralEvent::ServicesAdvertisement { id, .. }
        | CentralEvent::ManufacturerDataAdvertisement { id, .. }
        | CentralEvent::ServiceDataAdvertisement { id, .. } => Some(id),
        _ => None,
    }
}

/// Finds the printer. With `fresh`, the system's memory of it is not enough:
/// it must be advertising right now.
async fn find(session: &Session, address: &str, fresh: bool) -> Result<Peripheral, String> {
    let adapter = &session.adapter;
    if !fresh {
        let known = adapter.peripherals().await.unwrap_or_default();
        if let Some(p) = known.into_iter().find(|p| address_of(p).eq_ignore_ascii_case(address)) {
            return Ok(p);
        }
    }
    let _discovery = session.discovery.lock().await;
    let mut events = adapter.events().await.map_err(|e| e.to_string())?;
    adapter
        .start_scan(ScanFilter { services: vec![SERVICE_UUID] })
        .await
        .map_err(|e| format!("Could not start scanning: {e}"))?;
    let search = async {
        while let Some(event) = events.next().await {
            if let Some(id) = seen(event)
                && let Ok(p) = adapter.peripheral(&id).await
                && address_of(&p).eq_ignore_ascii_case(address)
            {
                return Some(p);
            }
        }
        None
    };
    let result = timeout(FIND_TIMEOUT, search).await.ok().flatten();
    let _ = adapter.stop_scan().await;
    result.ok_or_else(|| "The printer is not in range. Switch it on, keep it close and try again.".to_string())
}

/// Brings up the link and checks that it really is a LetraTag.
async fn establish(p: &Peripheral) -> Result<(), String> {
    // A stale link from an earlier session makes GATT writes fail; start fresh.
    if p.is_connected().await.unwrap_or(false) {
        let _ = timeout(GATT_TIMEOUT, p.disconnect()).await;
    }
    timeout(CONNECT_TIMEOUT, p.connect())
        .await
        .map_err(|_| "Connecting timed out.".to_string())?
        .map_err(|e| format!("Could not connect: {e}"))?;
    gatt("Reading the printer services", p.discover_services()).await?;
    characteristics(p).map(|_| ()).ok_or_else(|| "This device does not look like a LetraTag printer.".to_string())
}

async fn open(session: &Session, address: &str) -> Result<Peripheral, String> {
    let mut error = String::new();
    for attempt in 0..CONNECT_ATTEMPTS {
        let p = find(session, address, attempt > 0).await?;
        match establish(&p).await {
            Ok(()) => return Ok(p),
            Err(e) => {
                eprintln!("connection attempt {} failed: {e}", attempt + 1);
                close(p).await;
                error = e;
            }
        }
        sleep(Duration::from_millis(500)).await;
    }
    Err(error)
}

async fn close(p: Peripheral) {
    let _ = timeout(GATT_TIMEOUT, p.disconnect()).await;
}

async fn device_of(p: &Peripheral) -> Device {
    let props = p.properties().await.ok().flatten().unwrap_or_default();
    Device { address: address_of(p), name: props.local_name.unwrap_or_else(|| "LetraTag 200B".into()), rssi: props.rssi }
}

fn characteristics(p: &Peripheral) -> Option<(Characteristic, Characteristic)> {
    let chars = p.characteristics();
    let get = |uuid| chars.iter().find(|c| c.uuid == uuid).cloned();
    Some((get(PRINT_REQUEST_UUID)?, get(PRINT_REPLY_UUID)?))
}

pub async fn connect(address: String) -> Result<Device, String> {
    let session = powered_session().await?;
    let mut slot = session.printer.lock().await;
    if let Some(old) = slot.take() {
        close(old).await;
    }
    let p = open(session, &address).await?;
    let device = device_of(&p).await;
    *slot = Some(p);
    Ok(device)
}

pub async fn disconnect() {
    if let Ok(session) = session().await
        && let Some(p) = session.printer.lock().await.take()
    {
        close(p).await;
    }
}

/// Emits whenever the link to `address` drops (printer asleep, off or out of range).
pub fn link_lost(address: &String) -> impl Stream<Item = ()> + use<> {
    let address = address.clone();
    iced::stream::channel(1, async move |mut out: Sender<()>| {
        let Ok(session) = session().await else { return };
        let Ok(mut events) = session.adapter.events().await else { return };
        // The link may already have dropped before we started listening.
        let lost = match session.printer.lock().await.as_ref() {
            Some(p) => !p.is_connected().await.unwrap_or(false),
            None => true,
        };
        if lost {
            let _ = out.send(()).await;
        }
        while let Some(event) = events.next().await {
            if let CentralEvent::DeviceDisconnected(id) = event
                && let Ok(p) = session.adapter.peripheral(&id).await
                && address_of(&p).eq_ignore_ascii_case(&address)
            {
                let _ = out.send(()).await;
            }
        }
    })
}

#[derive(Debug, PartialEq)]
enum JobError {
    /// The printer never got the whole job, so sending it again is safe.
    Incomplete(String),
    /// The job may already be printing; repeating it could waste tape.
    Unconfirmed(String),
}

/// How long to wait for the final status: printing takes longer the longer the label is.
fn reply_timeout(writes: &[Vec<u8>]) -> Duration {
    let columns = writes.iter().map(Vec::len).sum::<usize>() / 4;
    // The head burns 200 columns per inch; allow for a slow 5 mm/s.
    Duration::from_secs(30 + columns as u64 / 40)
}

async fn send_job(p: &Peripheral, writes: &[Vec<u8>], progress: &mut Sender<PrintEvent>) -> Result<PrintResult, JobError> {
    use JobError::{Incomplete, Unconfirmed};
    let (request, reply) = characteristics(p).ok_or_else(|| Incomplete("Printer services are missing.".into()))?;
    let mut notifications = gatt("Preparing the printer", p.notifications()).await.map_err(Incomplete)?;
    gatt("Preparing the printer", p.subscribe(&reply)).await.map_err(Incomplete)?;
    let total = writes.len();
    for (sent, chunk) in writes.iter().enumerate() {
        let last = sent + 1 == total;
        gatt("Sending the label", p.write(&request, chunk, WriteType::WithResponse))
            .await
            .map_err(|e| if last { Unconfirmed(unconfirmed(&e)) } else { Incomplete(e) })?;
        let _ = progress.send(PrintEvent::Progress { sent: sent + 1, total }).await;
    }
    let wait_reply = async {
        let mut first = true;
        while let Some(n) = notifications.next().await {
            if n.uuid != PRINT_REPLY_UUID {
                continue;
            }
            if let Some(result) = PrintResult::parse(&n.value, first)? {
                return Ok(result);
            }
            first = false;
        }
        Err("The printer disconnected.".to_string())
    };
    let result = timeout(reply_timeout(writes), wait_reply)
        .await
        .unwrap_or_else(|_| Err("The printer did not respond.".to_string()))
        .map_err(|e| Unconfirmed(unconfirmed(&e)));
    let _ = timeout(GATT_TIMEOUT, p.unsubscribe(&reply)).await;
    result
}

fn unconfirmed(cause: &str) -> String {
    format!("{cause} The label was already sent, so check the printer before printing again.")
}

async fn run_job(address: &str, writes: &[Vec<u8>], out: &mut Sender<PrintEvent>) -> Result<PrintResult, String> {
    let session = powered_session().await?;
    let mut slot = session.printer.lock().await;
    let mut retried = false;
    loop {
        let usable = match slot.as_ref() {
            Some(p) => address_of(p).eq_ignore_ascii_case(address) && p.is_connected().await.unwrap_or(false),
            None => false,
        };
        if !usable {
            let _ = out.send(PrintEvent::Connecting).await;
            if let Some(old) = slot.take() {
                close(old).await;
            }
            *slot = Some(open(session, address).await?);
        }
        let p = slot.as_ref().expect("connected above");
        let _ = out.send(PrintEvent::Connected(device_of(p).await)).await;
        let error = match send_job(p, writes, out).await {
            Ok(result) => return Ok(result),
            Err(error) => error,
        };
        if let Some(old) = slot.take() {
            close(old).await;
        }
        match error {
            JobError::Incomplete(e) if !retried => {
                eprintln!("print failed ({e}); reconnecting and retrying");
                retried = true;
            }
            JobError::Incomplete(e) | JobError::Unconfirmed(e) => return Err(e),
        }
    }
}

/// Prints a job, connecting first if necessary. A job the printer only received
/// in part is sent once more over a new link; one it may be printing never is.
pub fn print(address: String, writes: Vec<Vec<u8>>) -> impl Stream<Item = PrintEvent> {
    iced::stream::channel(16, async move |mut out: Sender<PrintEvent>| {
        let result = run_job(&address, &writes, &mut out).await;
        let _ = out.send(PrintEvent::Done(result)).await;
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn long_labels_get_time_to_print() {
        let job = |columns: usize| protocol::print_job(&vec![0; columns * 4]);
        assert!(reply_timeout(&job(100)) < Duration::from_secs(40));
        // One metre of tape.
        assert!(reply_timeout(&job(protocol::MAX_LABEL_DOTS)) > Duration::from_secs(200));
    }

    #[test]
    fn printer_names_are_readable() {
        assert_eq!(display_name("Letratag DC5475121A2B"), "LetraTag 200B · 1A2B");
        assert_eq!(display_name("Office"), "Office");
    }
}
