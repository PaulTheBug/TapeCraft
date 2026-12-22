// App state: the label being designed, preferences, printer link and history.
// Persisted like the desktop `store.rs` (same field names, same clamps).
import 'dart:async';
import 'dart:convert';

import 'package:flutter/foundation.dart';
import 'package:flutter/services.dart' show TextSelection;
import 'package:shared_preferences/shared_preferences.dart';

import 'engine.dart';
import 'printer.dart';

const historyLen = 8;
const _storeKey = 'state';

enum LinkState { offline, connecting, online }

/// Where the values for `{1}`, `{2}`… come from. Names match the engine's `Source`.
enum SeriesKind { single, numbers, list }

class Notice {
  Notice(this.title, this.detail, {this.error = false, this.warning = false, this.undo});
  final String title, detail;
  final bool error, warning;
  final void Function()? undo;
}

/// Label [label] of [labels] is being sent, [sent] of its [chunks] so far.
class PrintProgress {
  PrintProgress({required this.label, required this.labels, required this.sent, required this.chunks});
  final int label, labels, sent, chunks;
}

/// A label the user saved for reuse.
class Favorite {
  Favorite(this.name, this.label);
  final String name;
  final LabelJson label;
}

class AppState extends ChangeNotifier {
  AppState._(this._prefs, this.catalog, this.label, this.link) {
    link.onLost = _linkLost;
  }

  static Future<AppState> load({PrinterLink? link}) async {
    final prefs = await SharedPreferences.getInstance();
    final catalog = Engine.instance.catalog();
    final defaults = Map<String, dynamic>.from(catalog['defaultLabel'] as Map);
    Map<String, dynamic> stored = {};
    try {
      stored = jsonDecode(prefs.getString(_storeKey) ?? '{}') as Map<String, dynamic>;
    } catch (_) {}
    final state = AppState._(prefs, catalog, defaults, link ?? PrinterLink());
    state.stretch = ((stored['stretch'] as num?)?.toInt() ?? 2).clamp(1, 4);
    state.scanSeconds = ((stored['scanSeconds'] as num?)?.toInt() ?? 5).clamp(2, 30);
    state.ensureMac = stored['ensureMac'] as bool? ?? false;
    final printer = stored['printer'];
    if (printer is Map) state.savedPrinter = Printer(printer['address'] as String, printer['name'] as String);
    // Stored labels pass through the engine's validation, so a damaged file never crashes rendering.
    LabelJson? valid(Object? l) {
      if (l is! Map) return null;
      try {
        final candidate = {...defaults, ...l.cast<String, dynamic>()};
        Engine.instance.summary(candidate);
        return candidate;
      } catch (_) {
        return null;
      }
    }
    state.history = [for (final l in (stored['history'] as List? ?? const [])) ?valid(l)].take(historyLen).toList();
    state.favorites = [
      for (final f in (stored['favorites'] as List? ?? const []))
        if (f is Map && f['name'] is String)
          if (valid(f['label']) case final l?) Favorite(f['name'] as String, l),
    ];
    state.label = _withoutPrefix(valid(stored['draft']) ?? defaults);
    state._render();
    if (state.savedPrinter != null) unawaited(state.connect(state.savedPrinter!, quiet: true));
    return state;
  }

  final SharedPreferences _prefs;
  final Map<String, dynamic> catalog;
  final PrinterLink link;

  LabelJson label;
  int stretch = 2;
  int scanSeconds = 5;
  bool ensureMac = false;
  Printer? savedPrinter;
  List<LabelJson> history = [];
  List<Favorite> favorites = [];

  // The print job around the label. Not saved: it belongs to one session.
  int copies = 1;
  SeriesKind series = SeriesKind.single;
  String numbersFrom = '1', numbersTo = '10', listText = '';
  bool listHeader = false;
  PrintPlan plan = PrintPlan(const [[]], null, null);
  int get labelCount => plan.rows.length * copies;

  /// Text field and selection where symbols go; the last one the user touched.
  ({String field, TextSelection selection})? cursor;

  LinkState linkState = LinkState.offline;
  Printer? printer;
  PrintProgress? printing;
  bool stopping = false;
  RenderedLabel? preview;
  String? renderError;

  bool scanning = false;
  List<Printer>? scanResults;
  String? scanError;

  /// One-shot messages for the UI (shown as snack bars).
  final notices = StreamController<Notice>.broadcast();
  Timer? _persistTimer;

  int get maxLabels => catalog['maxLabels'] as int;
  bool get isCode => label['mode'] != 'text';

  static String today() {
    final d = DateTime.now();
    return '${d.year}-${d.month.toString().padLeft(2, '0')}-${d.day.toString().padLeft(2, '0')}';
  }

  List<Map<String, dynamic>> options(String key) => (catalog[key] as List).cast<Map<String, dynamic>>();
  List<String> strings(String key) => (catalog[key] as List).cast<String>();
  List<String> get customSvgs => (label['customIconSvgs'] as List? ?? const []).cast<String>();

  void _render() {
    try {
      plan = Engine.instance.plan(label, {
        'copies': copies,
        'source': switch (series) {
          SeriesKind.single => {'kind': 'single'},
          SeriesKind.numbers => {'kind': 'numbers', 'from': numbersFrom, 'to': numbersTo},
          SeriesKind.list => {'kind': 'list', 'text': listText, 'header': listHeader},
        },
      });
      // A series shows its first label.
      final shown = plan.rows.isEmpty ? label : Engine.instance.fill(label, plan.rows.first);
      preview = Engine.instance.render(shown, stretch, today());
      renderError = null;
    } catch (e) {
      renderError = e.toString();
    }
  }

  void _notify(Notice n) => notices.add(n);

  /// Applies an edit to the label, re-renders and schedules a draft save.
  void edit(void Function(LabelJson l) change) {
    final next = Map<String, dynamic>.from(label);
    change(next);
    label = next;
    _render();
    notifyListeners();
    _persistTimer?.cancel();
    _persistTimer = Timer(const Duration(milliseconds: 600), _save);
  }

  void set(String key, Object value) => edit((l) => l[key] = value);
  void toggle(String key) => edit((l) => l[key] = !(l[key] as bool));

  /// Changes how many labels are printed and what fills them.
  void setBatch(void Function() change) {
    change();
    copies = copies.clamp(1, maxLabels);
    _render();
    notifyListeners();
  }

  /// Inserts text (symbol, emoji, `{1}`, `[SVG n]`) at the cursor, replacing the selection.
  void insert(String text) {
    final fields = isCode ? ['barcode'] : ['line1', if (label['twoLines'] == true) 'line2'];
    var at = cursor;
    if (at == null || !fields.contains(at.field)) {
      final field = fields.lastWhere((f) => (label[f] as String).isNotEmpty, orElse: () => fields.first);
      at = (field: field, selection: TextSelection.collapsed(offset: (label[field] as String).length));
    }
    final (:field, :selection) = at;
    final value = label[field] as String;
    final start = selection.start.clamp(0, value.length), end = selection.end.clamp(start, value.length);
    cursor = (field: field, selection: TextSelection.collapsed(offset: start + text.length));
    set(field, value.replaceRange(start, end, text));
  }

  /// The separate leading symbol of older labels prints exactly like text in front
  /// of line 1, so it is moved there, where it can be seen and edited.
  static LabelJson _withoutPrefix(LabelJson l) =>
      l['icon'] == '' ? l : {...l, 'icon': '', 'line1': '${l['icon']} ${l['line1']}'};

  /// Swaps in another label; the user can take it back from the notice.
  void replace(LabelJson next, {required String title}) {
    final before = label;
    _swap(_withoutPrefix(next));
    final changed = jsonEncode(before) != jsonEncode(label);
    _notify(Notice(title, changed ? 'It replaced your previous label.' : summaryOf(label), undo: changed ? () => _swap(before) : null));
  }

  /// Opens the label from a link, on its own or inside a pasted message.
  void openLink(String text) {
    final LabelJson received;
    try {
      received = _withoutPrefix(Engine.instance.fromLink(text));
    } catch (e) {
      _notify(Notice('Could not open the link', e is EngineException ? e.message : e.toString(), error: true));
      return;
    }
    final before = label;
    if (jsonEncode(received) != jsonEncode(before) && !_isEmpty(before)) {
      // Unlike a template, a link can arrive any time: keep unfinished work.
      history = [before, ...history.where((l) => jsonEncode(l) != jsonEncode(before))].take(historyLen).toList();
    }
    replace(received, title: 'Label received');
  }

  static bool _isEmpty(LabelJson l) => l['mode'] == 'text'
      ? '${l['line1']}${l['line2']}'.trim().isEmpty && (l['customIconSvgs'] as List).isEmpty && l['showDate'] != true
      : (l['barcode'] as String).trim().isEmpty;

  void _swap(LabelJson next) {
    cursor = null;
    edit((l) => l
      ..clear()
      ..addAll(next));
  }

  void applyTemplate(int index) {
    try {
      replace(Engine.instance.applyTemplate(label, index), title: 'Template applied');
    } catch (e) {
      _notify(Notice('Template failed', e.toString(), error: true));
    }
  }

  bool hasFavorite(String name) => favorites.any((f) => f.name == name.trim());

  /// Saves the current label for reuse, replacing a favorite of the same name.
  void saveFavorite(String name) {
    final favorite = Favorite(name.trim(), label);
    final index = favorites.indexWhere((f) => f.name == favorite.name);
    favorites = [...favorites];
    index < 0 ? favorites.add(favorite) : favorites[index] = favorite;
    notifyListeners();
    unawaited(_save());
  }

  void removeFavorite(Favorite favorite) {
    favorites = [...favorites]..remove(favorite);
    notifyListeners();
    unawaited(_save());
  }

  /// Validates and adds an SVG icon; returns false (with a notice) if unusable.
  bool addSvg(String svg) {
    try {
      Engine.instance.checkSvg(svg);
    } catch (e) {
      _notify(Notice('Could not use this SVG', e.toString(), error: true));
      return false;
    }
    edit((l) => l['customIconSvgs'] = [...customSvgs, svg]);
    return true;
  }

  void removeSvg(int index) => edit((l) => l['customIconSvgs'] = [...customSvgs]..removeAt(index));

  void setPreferences({int? stretch, int? scanSeconds, bool? ensureMac}) {
    this.stretch = (stretch ?? this.stretch).clamp(1, 4);
    this.scanSeconds = (scanSeconds ?? this.scanSeconds).clamp(2, 30);
    this.ensureMac = ensureMac ?? this.ensureMac;
    _render();
    notifyListeners();
    _save();
  }

  Future<void> _save() async {
    _persistTimer?.cancel();
    final p = savedPrinter;
    await _prefs.setString(
      _storeKey,
      jsonEncode({
        'stretch': stretch,
        'scanSeconds': scanSeconds,
        'ensureMac': ensureMac,
        'printer': p == null ? null : {'address': p.address, 'name': p.name},
        'history': history,
        'favorites': [for (final f in favorites) {'name': f.name, 'label': f.label}],
        'draft': label,
      }),
    );
  }

  /// Saves immediately (e.g. when the app goes to the background).
  Future<void> flush() => _save();

  Future<void> scan() async {
    if (scanning) return;
    scanning = true;
    scanError = null;
    notifyListeners();
    try {
      scanResults = await link.scan(Duration(seconds: scanSeconds), ensureMac);
    } catch (e) {
      scanResults = null;
      scanError = e.toString();
    }
    scanning = false;
    notifyListeners();
  }

  Future<bool> connect(Printer target, {bool quiet = false}) async {
    linkState = LinkState.connecting;
    printer = target;
    notifyListeners();
    try {
      printer = await link.connect(target);
      linkState = link.isConnected ? LinkState.online : LinkState.offline;
      savedPrinter = Printer(printer!.address, printer!.name);
      await _save();
      notifyListeners();
      return true;
    } catch (e) {
      linkState = LinkState.offline;
      printer = null;
      if (!quiet) _notify(Notice('Could not connect', e.toString(), error: true));
      notifyListeners();
      return false;
    }
  }

  void _linkLost() {
    // While printing, the job itself reconnects and reports the outcome.
    if (printing != null || linkState != LinkState.online) return;
    linkState = LinkState.offline;
    printer = null;
    notifyListeners();
  }

  Future<void> disconnect() async {
    linkState = LinkState.offline;
    printer = null;
    savedPrinter = null;
    notifyListeners();
    await _save();
    await link.disconnect();
  }

  String get printerAddress => (printer ?? savedPrinter)!.address;
  bool get hasPrinter => printer != null || savedPrinter != null;

  /// Prints every label of the current [plan], [copies] times each.
  Future<void> print() async {
    if (printing != null || !hasPrinter) return;
    if (plan.error case final problem?) {
      _notify(Notice('Cannot print yet', problem, error: true));
      return;
    }
    // Everything is prepared up front, so a bad label is found before any tape is used.
    final jobs = <List<Uint8List>>[];
    final design = label;
    try {
      for (final row in plan.rows) {
        jobs.add(Engine.instance.printJob(Engine.instance.fill(design, row), stretch, today()));
      }
    } catch (e) {
      _notify(Notice(plan.rows.length > 1 ? 'Cannot print label ${jobs.length + 1}' : 'Cannot print this label', e.toString(), error: true));
      return;
    }
    final address = printerAddress;
    final each = copies;
    final total = jobs.length * each;
    var done = 0;
    PrintReply? reply;
    Object? failure;
    stopping = false;
    try {
      while (done < total && !stopping) {
        final job = jobs[done ~/ each];
        void progress(int sent, int chunks) {
          printing = PrintProgress(label: done + 1, labels: total, sent: sent, chunks: chunks);
          notifyListeners();
        }

        progress(0, job.length);
        reply = await link.print(address, job, progress);
        if (!reply.printed) break;
        done++;
      }
    } catch (e) {
      failure = e;
    }
    linkState = link.isConnected ? LinkState.online : LinkState.offline;
    if (linkState == LinkState.online) printer ??= savedPrinter;
    if (done > 0) {
      history = [design, ...history.where((l) => jsonEncode(l) != jsonEncode(design))].take(historyLen).toList();
      unawaited(_save());
    }
    printing = null;
    notifyListeners();
    _notify(_outcome(done, total, reply, failure));
  }

  /// Lets the current label finish and skips the rest of the job.
  void stopPrinting() {
    stopping = true;
    notifyListeners();
  }

  Notice _outcome(int done, int total, PrintReply? reply, Object? failure) {
    final count = total > 1 ? ' $done of $total labels were printed.' : '';
    if (failure != null) return Notice('Print failed', '$failure$count', error: true);
    return switch (reply!.status) {
      PrintStatus.success || PrintStatus.successLowBattery when done < total => Notice('Stopped', count.trim(), warning: true),
      PrintStatus.success => Notice(total > 1 ? 'Printed $total labels' : 'Printed', total > 1 ? 'Tear them off and cut them apart.' : 'Tear off your label.'),
      PrintStatus.successLowBattery => Notice('Printed · battery low', 'Charge the LetraTag soon.', warning: true),
      PrintStatus.noCassette => Notice('No cassette detected', 'Open the lid, insert a LetraTag cassette and try again.$count', error: true),
      PrintStatus.lowBattery => Notice('Battery too low', 'Charge the LetraTag and try again.$count', error: true),
      PrintStatus.cancelled => Notice('Print cancelled', 'The job was cancelled on the printer.$count', warning: true),
      PrintStatus.failed => Notice('Print failed', 'The printer reported error code ${reply.code}. Try again.$count', error: true),
      PrintStatus.pending => Notice('Print failed', 'No final status from the printer.$count', error: true),
    };
  }

  String summaryOf(LabelJson l) {
    try {
      return Engine.instance.summary(l).summary;
    } catch (_) {
      return '(invalid)';
    }
  }

  void notify(Notice n) => _notify(n);
}
