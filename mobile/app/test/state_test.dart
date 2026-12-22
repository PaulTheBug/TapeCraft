// App state and editor against the real engine, with a fake printer link.
import 'dart:convert';

import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:shared_preferences/shared_preferences.dart';
import 'package:tapecraft/engine.dart';
import 'package:tapecraft/main.dart';
import 'package:tapecraft/printer.dart';
import 'package:tapecraft/state.dart';

class FakeLink extends PrinterLink {
  bool connected = false;
  final jobs = <List<Uint8List>>[];
  Future<PrintReply> Function(int job)? onPrint;

  @override
  bool get isConnected => connected;

  @override
  Future<Printer> connect(Printer printer) async {
    connected = true;
    return printer;
  }

  @override
  Future<void> disconnect() async => connected = false;

  @override
  Future<PrintReply> print(String address, List<Uint8List> writes, void Function(int, int) progress) async {
    connected = true;
    jobs.add(writes);
    progress(writes.length, writes.length);
    return onPrint == null ? PrintReply(PrintStatus.success, 0) : onPrint!(jobs.length);
  }
}

void main() {
  late FakeLink link;
  late AppState s;
  late List<Notice> notices;

  Future<void> start([Map<String, dynamic> stored = const {}]) async {
    SharedPreferences.setMockInitialValues({'state': jsonEncode(stored)});
    link = FakeLink();
    s = await AppState.load(link: link);
    notices = [];
    s.notices.stream.listen(notices.add);
    await s.connect(Printer('DC:54:75:12:1A:2B', 'Letratag'));
  }

  TestWidgetsFlutterBinding.ensureInitialized();
  setUp(start);

  test('a printer that switches itself off is shown as offline', () async {
    expect(s.linkState, LinkState.online);
    link.connected = false;
    link.onLost!();
    expect(s.linkState, LinkState.offline);
    // It stays remembered, so printing reconnects.
    s.set('line1', 'Tea');
    await s.print();
    expect((link.jobs.length, s.linkState), (1, LinkState.online));
  });

  test('a series prints every value, copies included', () async {
    s.set('line1', 'Cable {1}');
    s.setBatch(() => s
      ..series = SeriesKind.numbers
      ..numbersTo = '3'
      ..copies = 2);
    expect(s.labelCount, 6);
    await s.print();
    await pumpEventQueue();
    expect(link.jobs.length, 6);
    expect(link.jobs[0], link.jobs[1]);
    expect(link.jobs[0], isNot(link.jobs[2]));
    expect(link.jobs[4], Engine.instance.printJob({...s.label, 'line1': 'Cable 3'}, s.stretch, AppState.today()));
    expect(notices.last.title, 'Printed 6 labels');
    expect(s.history.single['line1'], 'Cable {1}');
  });

  test('a series ends at the first problem and says how far it got', () async {
    s.set('line1', 'Tea');
    s.setBatch(() => s.copies = 5);
    link.onPrint = (job) async => PrintReply(job == 3 ? PrintStatus.noCassette : PrintStatus.success, 0);
    await s.print();
    await pumpEventQueue();
    expect(link.jobs.length, 3);
    expect(notices.last.detail, contains('2 of 5 labels'));

    link.onPrint = (_) async => throw JobUnconfirmed('Gone.');
    await s.print();
    expect(link.jobs.length, 4);
    expect(s.printing, isNull);
  });

  test('a series can be stopped after the current label', () async {
    s.set('line1', 'Tea');
    s.setBatch(() => s.copies = 5);
    link.onPrint = (job) async {
      if (job == 2) s.stopPrinting();
      return PrintReply(PrintStatus.success, 0);
    };
    await s.print();
    await pumpEventQueue();
    expect((link.jobs.length, notices.last.title), (2, 'Stopped'));
  });

  test('nothing is printed when one label of a series is unusable', () async {
    s.edit((l) => l
      ..['mode'] = 'qr'
      ..['barcode'] = '{1}');
    s.setBatch(() => s
      ..series = SeriesKind.list
      ..listText = 'ok\n${'x' * 40}');
    expect(s.plan.error, startsWith('Label 2:'));
    await s.print();
    expect(link.jobs, isEmpty);
  });

  test('barcodes name the characters they drop', () {
    s.edit((l) => l
      ..['mode'] = 'barcode'
      ..['barcode'] = 'Müller');
    expect(s.plan.warning, contains('ü'));
    s.set('mode', 'qr');
    expect((s.plan.warning, s.plan.error), (null, null));
  });

  test('replacing a label can be undone', () async {
    s.set('line1', 'My work');
    s.applyTemplate(2);
    await pumpEventQueue();
    // The template's leading symbol becomes ordinary text.
    expect((s.label['line1'], s.label['icon']), ('→ HDMI', ''));
    notices.last.undo!();
    expect(s.label['line1'], 'My work');
  });

  test('symbols replace the selection in the field used last', () {
    s.edit((l) => l
      ..['line1'] = 'Salt Pepper'
      ..['twoLines'] = true
      ..['line2'] = 'x');
    s.cursor = (field: 'line1', selection: const TextSelection(baseOffset: 4, extentOffset: 5));
    s.insert('😀');
    s.insert('!');
    expect(s.label['line1'], 'Salt😀!Pepper');
    s.cursor = null;
    s.insert('★');
    expect(s.label['line2'], 'x★');
  });

  test('favorites are saved, replaced by name and restored', () async {
    s.set('line1', 'One');
    s.saveFavorite('Box');
    s.set('line1', 'Two');
    s.saveFavorite(' Box ');
    s.saveFavorite('Other');
    await s.flush();
    final again = await AppState.load(link: FakeLink());
    expect([for (final f in again.favorites) (f.name, f.label['line1'])], [('Box', 'Two'), ('Other', 'Two')]);
    s.removeFavorite(s.favorites.first);
    expect(s.favorites.single.name, 'Other');
  });

  test('a link brings the label and keeps unfinished work', () async {
    final sent = {...s.label, 'line1': 'Müller 😀', 'bold': false};
    final link = Engine.instance.toLink(sent);
    s.openLink(link);
    expect(s.label, sent);
    expect(s.history, isEmpty);

    s.set('line1', 'My work');
    s.openLink('Look at this:\n$link\nBye');
    expect((s.label['line1'], s.history.single['line1']), ('Müller 😀', 'My work'));

    s.openLink('tapecraft://label/abc');
    await pumpEventQueue();
    expect((s.label['line1'], notices.last.error), ('Müller 😀', true));
  });

  testWidgets('links from the platform open at start and while running', (tester) async {
    const channel = MethodChannel('tapecraft/links');
    final messenger = tester.binding.defaultBinaryMessenger;
    String link(String text) => Engine.instance.toLink({...s.label, 'line1': text});
    final first = link('First'), second = link('Second');
    messenger.setMockMethodCallHandler(channel, (_) async => first);
    addTearDown(() => messenger.setMockMethodCallHandler(channel, null));
    // Not pumpAndSettle: the preview image never finishes decoding here.
    Future<void> settle() async {
      await tester.pump();
      await tester.pump(const Duration(seconds: 1));
      await tester.pump();
    }

    await tester.pumpWidget(TapeCraftApp(state: s));
    await settle();
    expect(s.label['line1'], 'First');

    await tester.tap(find.byIcon(Icons.more_vert));
    await settle();
    await tester.tap(find.text('Settings'));
    await settle();
    await messenger.handlePlatformMessage(channel.name, channel.codec.encodeMethodCall(MethodCall('open', second)), (_) {});
    await settle();
    expect(s.label['line1'], 'Second');
    expect(find.byType(BottomSheet), findsNothing);
    await tester.pump(const Duration(seconds: 10));
  });

  testWidgets('a symbol lands at the cursor and undo is offered', (tester) async {
    tester.view.physicalSize = const Size(1080, 4800);
    tester.view.devicePixelRatio = 2;
    addTearDown(tester.view.reset);
    s.set('line1', 'Salt');
    await tester.pumpWidget(TapeCraftApp(state: s));
    final field = find.widgetWithText(TextField, 'Salt');
    await tester.showKeyboard(field);
    tester.testTextInput.updateEditingValue(const TextEditingValue(text: 'Salt', selection: TextSelection.collapsed(offset: 1)));
    await tester.pump();
    final symbol = s.strings('symbols').first;
    await tester.tap(find.widgetWithText(ChoiceChip, symbol));
    await tester.pump();
    expect(s.label['line1'], 'S${symbol}alt');

    await tester.tap(find.text('Numbers'));
    await tester.pump();
    expect(tester.widget<FilledButton>(find.byWidgetPredicate((w) => w is FilledButton)).onPressed, isNull);
    await tester.tap(find.text('Insert {1}'));
    await tester.pump();
    expect(s.label['line1'], 'S$symbol{1}alt');
    expect(find.text('Print 10'), findsOneWidget);

    s.applyTemplate(0);
    await tester.pump();
    await tester.pump(const Duration(seconds: 1));
    await tester.tap(find.text('Undo'));
    await tester.pump();
    expect(s.label['line1'], 'S$symbol{1}alt');
    expect(tester.takeException(), isNull);
    await tester.pump(const Duration(seconds: 10));
  });
}
