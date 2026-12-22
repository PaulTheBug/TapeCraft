// Bluetooth LE transport for the LetraTag LT-200B, mirroring the desktop
// `src/ble.rs`: scan by name, connect, write the job chunks with response,
// then wait for the `ESC R` status notification.
import 'dart:async';
import 'dart:io';

import 'package:flutter/foundation.dart';
import 'package:flutter_blue_plus/flutter_blue_plus.dart';

import 'engine.dart';

final _service = Guid('be3dd650-2b3d-42f1-99c1-f0f749dd0678');
final _request = Guid('be3dd651-2b3d-42f1-99c1-f0f749dd0678');
final _reply = Guid('be3dd652-2b3d-42f1-99c1-f0f749dd0678');

class Printer {
  Printer(this.address, this.name, [this.rssi]);
  final String address, name;
  final int? rssi;
}

class PrinterException implements Exception {
  PrinterException(this.message);
  final String message;
  @override
  String toString() => message;
}

/// The whole job was sent but its outcome is unknown; repeating it could waste tape.
class JobUnconfirmed extends PrinterException {
  JobUnconfirmed(String cause) : super('$cause The label was already sent, so check the printer before printing again.');
}

class PrinterLink {
  BluetoothDevice? _device;
  StreamSubscription<BluetoothConnectionState>? _watch;

  /// Called when an open link drops by itself, also while idle.
  VoidCallback? onLost;
  bool _busy = false;

  bool get isConnected => _device?.isConnected ?? false;

  Future<void> _ensureAdapterOn() async {
    if (!await FlutterBluePlus.isSupported) throw PrinterException('This phone has no Bluetooth LE.');
    var state = FlutterBluePlus.adapterStateNow;
    if (state == BluetoothAdapterState.unknown) {
      state = await FlutterBluePlus.adapterState.firstWhere((s) => s != BluetoothAdapterState.unknown).timeout(const Duration(seconds: 3), onTimeout: () => state);
    }
    if (state == BluetoothAdapterState.unauthorized) {
      throw PrinterException('Bluetooth permission was denied. Allow "Nearby devices" for TapeCraft in the system settings.');
    }
    if (state != BluetoothAdapterState.on) {
      if (Platform.isAndroid) {
        try {
          await FlutterBluePlus.turnOn();
          await FlutterBluePlus.adapterState.firstWhere((s) => s == BluetoothAdapterState.on).timeout(const Duration(seconds: 10));
          return;
        } catch (_) {}
      }
      throw PrinterException('Bluetooth is switched off.');
    }
  }

  /// LetraTags advertise as `Letratag <MAC without colons>`; on Android the
  /// suffix must match the address, which filters out look-alike devices.
  Printer? _asPrinter(ScanResult r, bool ensureMac) {
    final name = r.advertisementData.advName.isNotEmpty ? r.advertisementData.advName : r.device.platformName;
    final address = r.device.remoteId.str;
    if (!name.startsWith('Letratag')) return null;
    if (Platform.isAndroid) {
      if (!name.toUpperCase().endsWith(address.replaceAll(':', '').toUpperCase())) return null;
      if (ensureMac && !Engine.instance.isEspressif(address)) return null;
    }
    return Printer(address, name, r.rssi);
  }

  /// Scans until [maxWait] passes or (after a short grace period) a printer is found.
  Future<List<Printer>> scan(Duration maxWait, bool ensureMac) async {
    await _ensureAdapterOn();
    final found = <String, Printer>{};
    final done = Completer<void>();
    final started = DateTime.now();
    final sub = FlutterBluePlus.onScanResults.listen((results) {
      for (final r in results) {
        final p = _asPrinter(r, ensureMac);
        if (p != null) found[p.address] = p;
      }
      if (found.isNotEmpty && !done.isCompleted) {
        final grace = const Duration(seconds: 2) - DateTime.now().difference(started);
        Future.delayed(grace.isNegative ? Duration.zero : grace, () => done.isCompleted ? null : done.complete());
      }
    });
    try {
      await FlutterBluePlus.startScan(withServices: [_service], timeout: maxWait);
      await Future.any([done.future, FlutterBluePlus.isScanning.where((s) => !s).first]);
    } finally {
      await sub.cancel();
      await FlutterBluePlus.stopScan();
    }
    return found.values.toList()..sort((a, b) => (b.rssi ?? -999).compareTo(a.rssi ?? -999));
  }

  Future<BluetoothDevice> _open(String address) async {
    await _ensureAdapterOn();
    final device = BluetoothDevice.fromId(address);
    // A stale link from an earlier session makes GATT writes fail; start fresh.
    if (device.isConnected) await device.disconnect();
    try {
      // connect() also negotiates a 512-byte MTU on Android, so job chunks go out whole.
      await device.connect(timeout: const Duration(seconds: 20));
    } on TimeoutException {
      throw PrinterException('Connecting timed out. Is the printer switched on and in range?');
    } catch (e) {
      throw PrinterException('Could not connect: ${_describe(e)}');
    }
    try {
      await _characteristics(device);
    } catch (_) {
      await device.disconnect();
      throw PrinterException('This device does not look like a LetraTag printer.');
    }
    return device;
  }

  Future<(BluetoothCharacteristic, BluetoothCharacteristic)> _characteristics(BluetoothDevice device) async {
    final services = device.servicesList.isNotEmpty ? device.servicesList : await device.discoverServices();
    final service = services.firstWhere((s) => s.uuid == _service);
    return (
      service.characteristics.firstWhere((c) => c.uuid == _request),
      service.characteristics.firstWhere((c) => c.uuid == _reply),
    );
  }

  /// Opens a link and watches it, so a printer that switches itself off is noticed.
  Future<void> _attach(String address) async {
    await _detach();
    final device = _device = await _open(address);
    _watch = device.connectionState.listen((s) {
      if (s == BluetoothConnectionState.disconnected) onLost?.call();
    });
  }

  Future<void> _detach() async {
    final device = _device;
    _device = null;
    await _watch?.cancel();
    _watch = null;
    await device?.disconnect();
  }

  Future<Printer> connect(Printer printer) async {
    await _attach(printer.address);
    final name = _device!.platformName;
    return Printer(printer.address, name.isNotEmpty ? name : printer.name);
  }

  Future<void> disconnect() => _detach();

  Future<PrintReply> _sendJob(BluetoothDevice device, List<Uint8List> writes, void Function(int sent, int total) progress) async {
    final (request, reply) = await _characteristics(device);
    final replies = StreamController<List<int>>();
    final sub = reply.onValueReceived.listen(replies.add);
    final disconnected = device.connectionState.where((s) => s == BluetoothConnectionState.disconnected).listen((_) {
      replies.addError(PrinterException('The printer disconnected before reporting a result.'));
    });
    try {
      await reply.setNotifyValue(true);
      return await transferJob(
        writes: writes,
        write: (chunk) => request.write(chunk, allowLongWrite: true),
        replies: replies.stream,
        progress: progress,
        timeout: replyTimeout(writes),
      );
    } finally {
      await sub.cancel();
      await disconnected.cancel();
      // Not awaited: without a listener (a write failed) this future never completes.
      unawaited(replies.close());
      if (device.isConnected) await reply.setNotifyValue(false).catchError((_) => false);
    }
  }

  /// Sends a print job, connecting first if necessary.
  Future<PrintReply> print(String address, List<Uint8List> writes, void Function(int sent, int total) progress) async {
    if (_busy) throw PrinterException('A label is already printing.');
    _busy = true;
    try {
      if (!isConnected || _device!.remoteId.str != address) await _attach(address);
      return await sendWithRetry(() => _sendJob(_device!, writes, progress), () => _attach(address));
    } on PrinterException {
      rethrow;
    } catch (e) {
      throw PrinterException(_describe(e));
    } finally {
      _busy = false;
    }
  }
}

String _describe(Object e) => e is FlutterBluePlusException ? (e.description ?? e.function) : e.toString();

/// How long to wait for the final status: printing takes longer the longer the label is.
Duration replyTimeout(List<Uint8List> writes) {
  final columns = writes.fold(0, (sum, w) => sum + w.length) ~/ 4;
  // The head burns 200 columns per inch; allow for a slow 5 mm/s.
  return Duration(seconds: 30 + columns ~/ 40);
}

/// Writes a job and waits for its final status. Once the last chunk is under way
/// the label may be printing, so every later failure is a [JobUnconfirmed].
Future<PrintReply> transferJob({
  required List<Uint8List> writes,
  required Future<void> Function(Uint8List chunk) write,
  required Stream<List<int>> replies,
  required void Function(int sent, int total) progress,
  required Duration timeout,
}) async {
  for (final (i, chunk) in writes.indexed) {
    try {
      await write(chunk);
    } catch (e) {
      if (i == writes.length - 1) throw JobUnconfirmed(_describe(e));
      rethrow;
    }
    progress(i + 1, writes.length);
  }
  try {
    var first = true;
    await for (final data in replies.timeout(timeout)) {
      final result = Engine.instance.parseReply(data, first);
      if (result.status != PrintStatus.pending) return result;
      first = false;
    }
  } on TimeoutException {
    throw JobUnconfirmed('The printer did not respond.');
  } catch (e) {
    throw JobUnconfirmed(_describe(e));
  }
  throw JobUnconfirmed('The printer disconnected before reporting a result.');
}

/// Sends a job the printer only received in part once more over a new link.
/// One it may already be printing is never repeated.
Future<PrintReply> sendWithRetry(Future<PrintReply> Function() send, Future<void> Function() reconnect) async {
  try {
    return await send();
  } on JobUnconfirmed {
    rethrow;
  } catch (_) {
    await reconnect();
    return send();
  }
}
