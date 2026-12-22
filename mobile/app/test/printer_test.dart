// The job transfer without Bluetooth: what is repeated and what never is.
import 'dart:async';
import 'dart:typed_data';

import 'package:flutter_test/flutter_test.dart';
import 'package:tapecraft/engine.dart';
import 'package:tapecraft/printer.dart';

const pending = [27, 82, 1], success = [27, 82, 0];

void main() {
  final writes = [for (var i = 0; i < 3; i++) Uint8List(4)];

  /// Runs a job whose nth write (counted over all attempts) may fail.
  Future<({PrintReply? reply, Object? error, int sent, int reconnects})> run({
    int? failingWrite,
    Stream<List<int>> Function()? replies,
    Duration timeout = const Duration(seconds: 5),
  }) async {
    var sent = 0, reconnects = 0;
    Future<PrintReply> send() => transferJob(
          writes: writes,
          write: (_) async {
            if (++sent == failingWrite) throw PrinterException('link lost');
          },
          replies: replies?.call() ?? Stream.fromIterable([pending, success]),
          progress: (_, _) {},
          timeout: timeout,
        );
    try {
      final reply = await sendWithRetry(send, () async => reconnects++);
      return (reply: reply, error: null, sent: sent, reconnects: reconnects);
    } catch (e) {
      return (reply: null, error: e, sent: sent, reconnects: reconnects);
    }
  }

  test('a complete job is sent once', () async {
    final r = await run();
    expect((r.reply!.status, r.sent, r.reconnects), (PrintStatus.success, 3, 0));
  });

  test('a job the printer only got in part is sent again', () async {
    final r = await run(failingWrite: 2);
    expect((r.reply!.status, r.sent, r.reconnects), (PrintStatus.success, 5, 1));
  });

  test('a job that may have printed is never sent again', () async {
    final silent = StreamController<List<int>>();
    for (final r in [
      await run(failingWrite: 3),
      await run(replies: () => silent.stream, timeout: const Duration(milliseconds: 20)),
      await run(replies: () => const Stream.empty()),
      await run(replies: () => Stream.error(PrinterException('disconnected'))),
      await run(replies: () => Stream.value([1, 2, 3])),
    ]) {
      expect(r.error, isA<JobUnconfirmed>());
      expect((r.sent, r.reconnects), (3, 0));
    }
  });

  test('long labels get time to print', () {
    List<Uint8List> job(int columns) => [Uint8List(columns * 4)];
    expect(replyTimeout(job(100)), lessThan(const Duration(seconds: 40)));
    // One metre of tape.
    expect(replyTimeout(job(8000)), greaterThan(const Duration(seconds: 200)));
  });
}
