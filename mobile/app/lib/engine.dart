// Bindings to the Rust label engine (mobile/native, `libtapecraft_ffi.so`).
//
// The engine is the same code the desktop app runs: label format, rasterizer
// and LetraTag protocol, so preview and print are byte-identical across apps.
import 'dart:convert';
import 'dart:ffi';
import 'dart:typed_data';

import 'package:ffi/ffi.dart';

typedef LabelJson = Map<String, dynamic>;

final class _Buffer extends Struct {
  @Bool()
  external bool ok;
  external Pointer<Uint8> ptr;
  @Size()
  external int len;
}

class EngineException implements Exception {
  EngineException(this.message);
  final String message;
  @override
  String toString() => message;
}

class RenderedLabel {
  RenderedLabel(this.width, this.height, this.dots, this.lengthMm, this.rgba);
  final int width, height, dots, lengthMm;
  final Uint8List rgba;
}

/// Printer status after a job, as reported in `ESC R <code>`.
enum PrintStatus { pending, success, successLowBattery, cancelled, lowBattery, noCassette, failed }

class PrintReply {
  PrintReply(this.status, this.code);
  final PrintStatus status;
  final int code;
  bool get printed => status == PrintStatus.success || status == PrintStatus.successLowBattery;
}

/// What a print job will produce: one row of values per distinct label.
class PrintPlan {
  PrintPlan(this.rows, this.error, this.warning);
  final List<List<String>> rows;

  /// Why the job cannot be printed; [rows] is empty then.
  final String? error;
  final String? warning;
}

typedef _NoArgs = _Buffer Function();
typedef _Str = _Buffer Function(Pointer<Utf8>);
typedef _StrStr = _Buffer Function(Pointer<Utf8>, Pointer<Utf8>);
typedef _StrU32Str = _Buffer Function(Pointer<Utf8>, int, Pointer<Utf8>);
typedef _StrU32 = _Buffer Function(Pointer<Utf8>, int);
typedef _U32StrU32 = _Buffer Function(int, Pointer<Utf8>, int);
typedef _Reply = _Buffer Function(Pointer<Uint8>, int, bool);

class Engine {
  Engine._(DynamicLibrary lib)
      : _catalog = lib.lookupFunction<_Buffer Function(), _NoArgs>('tc_catalog'),
        _render = lib.lookupFunction<_Buffer Function(Pointer<Utf8>, Uint32, Pointer<Utf8>), _StrU32Str>('tc_render'),
        _printJob = lib.lookupFunction<_Buffer Function(Pointer<Utf8>, Uint32, Pointer<Utf8>), _StrU32Str>('tc_print_job'),
        _plan = lib.lookupFunction<_Buffer Function(Pointer<Utf8>, Pointer<Utf8>), _StrStr>('tc_plan'),
        _fill = lib.lookupFunction<_Buffer Function(Pointer<Utf8>, Pointer<Utf8>), _StrStr>('tc_fill'),
        _parseFile = lib.lookupFunction<_Buffer Function(Pointer<Utf8>), _Str>('tc_parse_file'),
        _serializeFile = lib.lookupFunction<_Buffer Function(Pointer<Utf8>), _Str>('tc_serialize_file'),
        _toLink = lib.lookupFunction<_Buffer Function(Pointer<Utf8>), _Str>('tc_to_link'),
        _fromLink = lib.lookupFunction<_Buffer Function(Pointer<Utf8>), _Str>('tc_from_link'),
        _summary = lib.lookupFunction<_Buffer Function(Pointer<Utf8>), _Str>('tc_summary'),
        _applyTemplate = lib.lookupFunction<_Buffer Function(Pointer<Utf8>, Uint32), _StrU32>('tc_apply_template'),
        _checkSvg = lib.lookupFunction<_Buffer Function(Pointer<Utf8>), _Str>('tc_check_svg'),
        _iconSearch = lib.lookupFunction<_Buffer Function(Uint32, Pointer<Utf8>, Uint32), _U32StrU32>('tc_icon_search'),
        _parseReply = lib.lookupFunction<_Buffer Function(Pointer<Uint8>, Size, Bool), _Reply>('tc_parse_reply'),
        _isEspressif = lib.lookupFunction<Bool Function(Pointer<Utf8>), bool Function(Pointer<Utf8>)>('tc_is_espressif'),
        _free = lib.lookupFunction<Void Function(_Buffer), void Function(_Buffer)>('tc_free');

  static final Engine instance = Engine._(DynamicLibrary.open('libtapecraft_ffi.so'));

  final _NoArgs _catalog;
  final _StrU32Str _render, _printJob;
  final _StrStr _plan, _fill;
  final _Str _parseFile, _serializeFile, _toLink, _fromLink, _summary, _checkSvg;
  final _StrU32 _applyTemplate;
  final _U32StrU32 _iconSearch;
  final _Reply _parseReply;
  final bool Function(Pointer<Utf8>) _isEspressif;
  final void Function(_Buffer) _free;

  /// Copies the result out of Rust memory, frees it, and throws on failure.
  Uint8List _take(_Buffer buffer) {
    final bytes = buffer.len == 0 ? Uint8List(0) : Uint8List.fromList(buffer.ptr.asTypedList(buffer.len));
    final ok = buffer.ok;
    _free(buffer);
    if (!ok) throw EngineException(utf8.decode(bytes, allowMalformed: true));
    return bytes;
  }

  T _withStrings<T>(List<String> args, T Function(List<Pointer<Utf8>>) f) {
    final pointers = [for (final a in args) a.toNativeUtf8(allocator: malloc)];
    try {
      return f(pointers);
    } finally {
      pointers.forEach(malloc.free);
    }
  }

  dynamic _json(Uint8List bytes) => jsonDecode(utf8.decode(bytes));

  /// Option lists, templates and the default label.
  Map<String, dynamic> catalog() => _json(_take(_catalog())) as Map<String, dynamic>;

  RenderedLabel render(LabelJson label, int stretch, String date) {
    final bytes = _withStrings([jsonEncode(label), date], (p) => _take(_render(p[0], stretch, p[1])));
    final header = ByteData.sublistView(bytes, 0, 16);
    int u(int i) => header.getUint32(i * 4, Endian.little);
    return RenderedLabel(u(0), u(1), u(2), u(3), Uint8List.sublistView(bytes, 16));
  }

  /// The GATT writes for printing [label]; throws if the label cannot be printed.
  List<Uint8List> printJob(LabelJson label, int stretch, String date) {
    final bytes = _withStrings([jsonEncode(label), date], (p) => _take(_printJob(p[0], stretch, p[1])));
    final writes = <Uint8List>[];
    final view = ByteData.sublistView(bytes);
    var offset = 0;
    while (offset < bytes.length) {
      final len = view.getUint16(offset, Endian.little);
      writes.add(Uint8List.sublistView(bytes, offset + 2, offset + 2 + len));
      offset += 2 + len;
    }
    return writes;
  }

  /// Checks printing [label] as described by [batch] (copies and source of values).
  PrintPlan plan(LabelJson label, Map<String, dynamic> batch) {
    final m = _json(_withStrings([jsonEncode(label), jsonEncode(batch)], (p) => _take(_plan(p[0], p[1])))) as Map<String, dynamic>;
    return PrintPlan([for (final row in m['rows'] as List) (row as List).cast<String>()], m['error'] as String?, m['warning'] as String?);
  }

  /// The label with its `{1}`, `{2}`… replaced by the values of [row].
  LabelJson fill(LabelJson label, List<String> row) =>
      row.isEmpty ? label : _json(_withStrings([jsonEncode(label), jsonEncode(row)], (p) => _take(_fill(p[0], p[1])))) as LabelJson;

  /// Validates an untrusted `.tapecraft.json` file.
  LabelJson parseFile(String source) => _json(_withStrings([source], (p) => _take(_parseFile(p[0])))) as LabelJson;

  /// The label as a `tapecraft://` link that carries all of it.
  String toLink(LabelJson label) => utf8.decode(_withStrings([jsonEncode(label)], (p) => _take(_toLink(p[0]))));

  /// Finds a `tapecraft://` link in untrusted [text] and validates its label.
  LabelJson fromLink(String text) => _json(_withStrings([text], (p) => _take(_fromLink(p[0])))) as LabelJson;

  String serializeFile(LabelJson label) => utf8.decode(_withStrings([jsonEncode(label)], (p) => _take(_serializeFile(p[0]))));

  ({String summary, String fileName}) summary(LabelJson label) {
    final m = _json(_withStrings([jsonEncode(label)], (p) => _take(_summary(p[0])))) as Map<String, dynamic>;
    return (summary: m['summary'] as String, fileName: m['fileName'] as String);
  }

  LabelJson applyTemplate(LabelJson label, int index) =>
      _json(_withStrings([jsonEncode(label)], (p) => _take(_applyTemplate(p[0], index)))) as LabelJson;

  /// Throws [EngineException] with the reason if [svg] is unusable.
  void checkSvg(String svg) => _withStrings([svg], (p) => _take(_checkSvg(p[0])));

  List<({String name, String svg})> iconSearch(int pack, String query, int limit) {
    final list = _json(_withStrings([query], (p) => _take(_iconSearch(pack, p[0], limit)))) as List<dynamic>;
    return [for (final i in list.cast<Map<String, dynamic>>()) (name: i['name'] as String, svg: i['svg'] as String)];
  }

  PrintReply parseReply(List<int> data, bool firstReply) {
    final ptr = malloc<Uint8>(data.isEmpty ? 1 : data.length);
    try {
      ptr.asTypedList(data.length).setAll(0, data);
      final m = _json(_take(_parseReply(ptr, data.length, firstReply))) as Map<String, dynamic>;
      return PrintReply(PrintStatus.values.byName(m['status'] as String), m['code'] as int);
    } finally {
      malloc.free(ptr);
    }
  }

  bool isEspressif(String address) => _withStrings([address], (p) => _isEspressif(p[0]));
}
