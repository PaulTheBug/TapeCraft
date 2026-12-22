// Bottom sheets (printers, templates, emoji, icon library, settings) and file actions.
import 'dart:convert';

import 'package:file_picker/file_picker.dart';
import 'package:material_ui/material_ui.dart';
import 'package:flutter/services.dart';
import 'package:flutter_svg/flutter_svg.dart';
import 'package:share_plus/share_plus.dart';

import 'engine.dart';
import 'state.dart';
import 'theme.dart';
import 'widgets.dart';

const _maxLabelFileBytes = 1000000;
const _maxSvgBytes = 256000;

Future<T?> _sheet<T>(BuildContext context, Widget Function(BuildContext) builder, {bool tall = false}) => showModalBottomSheet<T>(
      context: context,
      isScrollControlled: true,
      useSafeArea: true,
      builder: (context) => tall
          ? FractionallySizedBox(heightFactor: 0.88, child: builder(context))
          : Padding(padding: EdgeInsets.only(bottom: MediaQuery.viewInsetsOf(context).bottom), child: builder(context)),
    );

Widget _title(String text, {Widget? trailing}) => Padding(
      padding: const EdgeInsets.fromLTRB(20, 0, 12, 12),
      child: Row(children: [
        Expanded(child: Text(text, style: const TextStyle(fontSize: 20, fontWeight: FontWeight.bold))),
        ?trailing,
      ]),
    );

// ---------------------------------------------------------------- printers

Future<void> showPrinterSheet(BuildContext context, AppState s) {
  if (s.scanResults == null && !s.scanning && s.linkState != LinkState.online) s.scan();
  return _sheet(
    context,
    (context) => ListenableBuilder(
      listenable: s,
      builder: (context, _) {
        final online = s.linkState == LinkState.online ? s.printer : null;
        final results = s.scanResults ?? const [];
        return SafeArea(
          child: Column(mainAxisSize: MainAxisSize.min, crossAxisAlignment: CrossAxisAlignment.stretch, children: [
            _title(
              'Printer',
              trailing: s.scanning
                  ? const Padding(padding: EdgeInsets.all(12), child: SizedBox(width: 22, height: 22, child: CircularProgressIndicator(strokeWidth: 2.5)))
                  : TextButton.icon(onPressed: s.scan, icon: const Icon(Icons.bluetooth_searching), label: const Text('Scan')),
            ),
            if (online != null)
              ListTile(
                leading: const Icon(Icons.bluetooth_connected, color: accent),
                title: Text(online.name, style: const TextStyle(fontWeight: FontWeight.bold)),
                subtitle: Text('Connected · ${online.address}', style: const TextStyle(color: muted)),
                trailing: OutlinedButton(onPressed: s.printing == null ? s.disconnect : null, child: const Text('Disconnect')),
              ),
            if (s.scanError != null)
              ListTile(leading: const Icon(Icons.error_outline, color: danger), title: Text(s.scanError!), subtitle: const Text('Then tap Scan again.', style: TextStyle(color: muted))),
            if (s.scanning && results.isEmpty)
              const ListTile(leading: Icon(Icons.bluetooth_searching, color: accent), title: Text('Looking for printers nearby…', style: TextStyle(color: muted))),
            if (!s.scanning && s.scanResults != null && results.isEmpty)
              const ListTile(
                leading: Icon(Icons.info_outline, color: muted),
                title: Text('No LetraTag found'),
                subtitle: Text('Switch it on (the light should blink), keep it close and scan again.', style: TextStyle(color: muted)),
              ),
            for (final p in results.where((p) => p.address != online?.address))
              ListTile(
                leading: const Icon(Icons.print_outlined),
                title: Text(p.name, style: const TextStyle(fontWeight: FontWeight.bold)),
                subtitle: Text(p.address, style: const TextStyle(color: muted)),
                trailing: s.linkState == LinkState.connecting && s.printer?.address == p.address
                    ? const SizedBox(width: 22, height: 22, child: CircularProgressIndicator(strokeWidth: 2.5))
                    : Text(p.rssi == null ? '' : '${p.rssi} dBm', style: const TextStyle(color: muted, fontSize: 12)),
                onTap: s.linkState == LinkState.connecting || s.printing != null
                    ? null
                    : () async {
                        if (await s.connect(p) && context.mounted) Navigator.pop(context);
                      },
              ),
            const SizedBox(height: 12),
          ]),
        );
      },
    ),
  );
}

// ---------------------------------------------------------------- templates

Future<void> showTemplateSheet(BuildContext context, AppState s) {
  const icons = [Icons.badge_outlined, Icons.folder_outlined, Icons.cable, Icons.kitchen_outlined, Icons.warning_amber, Icons.event_outlined, Icons.mail_outline, Icons.view_week_outlined];
  final names = s.strings('templates');
  return _sheet(
    context,
    tall: true,
    (context) => ListenableBuilder(
      listenable: s,
      builder: (context, _) => SafeArea(
        child: Column(crossAxisAlignment: CrossAxisAlignment.stretch, children: [
          _title(
            'Templates',
            trailing: TextButton.icon(onPressed: () => _saveFavorite(context, s), icon: const Icon(Icons.bookmark_add_outlined), label: const Text('Save current')),
          ),
          Expanded(
            child: ListView(children: [
              for (final f in s.favorites)
                ListTile(
                  leading: const Icon(Icons.bookmark_outline, color: accent),
                  title: Text(f.name, maxLines: 1, overflow: TextOverflow.ellipsis),
                  subtitle: Text(s.summaryOf(f.label), style: const TextStyle(color: muted), maxLines: 1, overflow: TextOverflow.ellipsis),
                  trailing: IconButton(icon: const Icon(Icons.delete_outline), tooltip: 'Delete ${f.name}', onPressed: () => _deleteFavorite(context, s, f)),
                  onTap: () {
                    s.replace(f.label, title: f.name);
                    Navigator.pop(context);
                  },
                ),
              if (s.favorites.isEmpty)
                const Padding(
                  padding: EdgeInsets.fromLTRB(20, 0, 20, 16),
                  child: Text('Save a label you need again; it then appears here.', style: TextStyle(color: muted)),
                ),
              GridView.count(
                shrinkWrap: true,
                physics: const NeverScrollableScrollPhysics(),
                crossAxisCount: 2,
                childAspectRatio: 2.6,
                padding: const EdgeInsets.fromLTRB(16, 8, 16, 16),
                mainAxisSpacing: 10,
                crossAxisSpacing: 10,
                children: [
                  for (final (i, name) in names.indexed)
                    OutlinedButton.icon(
                      style: OutlinedButton.styleFrom(alignment: Alignment.centerLeft, side: const BorderSide(color: line), shape: RoundedRectangleBorder(borderRadius: BorderRadius.circular(14))),
                      icon: Icon(icons[i % icons.length], color: accent),
                      label: Text(name, style: const TextStyle(color: textColor)),
                      onPressed: () {
                        s.applyTemplate(i);
                        Navigator.pop(context);
                      },
                    ),
                ],
              ),
            ]),
          ),
        ]),
      ),
    ),
  );
}

Future<void> _saveFavorite(BuildContext context, AppState s) async {
  final name = await showDialog<String>(context: context, builder: (_) => _FavoriteDialog(state: s));
  if (name != null) s.saveFavorite(name);
}

Future<void> _deleteFavorite(BuildContext context, AppState s, Favorite f) async {
  final delete = await showDialog<bool>(
    context: context,
    builder: (context) => AlertDialog(
      title: Text('Delete “${f.name}”?'),
      actions: [
        TextButton(onPressed: () => Navigator.pop(context, false), child: const Text('Cancel')),
        FilledButton(onPressed: () => Navigator.pop(context, true), child: const Text('Delete')),
      ],
    ),
  );
  if (delete == true) s.removeFavorite(f);
}

class _FavoriteDialog extends StatefulWidget {
  const _FavoriteDialog({required this.state});
  final AppState state;

  @override
  State<_FavoriteDialog> createState() => _FavoriteDialogState();
}

class _FavoriteDialogState extends State<_FavoriteDialog> {
  late final _name = TextEditingController(text: widget.state.summaryOf(widget.state.label));

  @override
  void dispose() {
    _name.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) => ListenableBuilder(
        listenable: _name,
        builder: (context, _) {
          final empty = _name.text.trim().isEmpty;
          final exists = widget.state.hasFavorite(_name.text);
          void save() => Navigator.pop(context, _name.text);
          return AlertDialog(
            title: const Text('Save as template'),
            content: TextField(
              controller: _name,
              autofocus: true,
              maxLength: 60,
              decoration: InputDecoration(labelText: 'Name', helperText: exists ? 'Replaces the template with this name.' : null),
              onSubmitted: (_) => empty ? null : save(),
            ),
            actions: [
              TextButton(onPressed: () => Navigator.pop(context), child: const Text('Cancel')),
              FilledButton(onPressed: empty ? null : save, child: Text(exists ? 'Replace' : 'Save')),
            ],
          );
        },
      );
}

// ---------------------------------------------------------------- emoji

Future<void> showEmojiSheet(BuildContext context, AppState s) => _sheet(
      context,
      tall: true,
      (context) => Column(crossAxisAlignment: CrossAxisAlignment.stretch, children: [
        _title('Emoji'),
        Expanded(
          child: GridView.extent(
            maxCrossAxisExtent: 56,
            padding: const EdgeInsets.fromLTRB(12, 0, 12, 24),
            children: [
              for (final e in s.strings('emojis'))
                InkWell(
                  borderRadius: BorderRadius.circular(12),
                  onTap: () {
                    s.insert(e);
                    Navigator.pop(context);
                  },
                  child: Center(child: Text(e, style: const TextStyle(fontSize: 28))),
                ),
            ],
          ),
        ),
      ]),
    );

// ---------------------------------------------------------------- icon library

Future<void> showLibrarySheet(BuildContext context, AppState s) => _sheet(context, tall: true, (context) => _LibrarySheet(state: s));

class _LibrarySheet extends StatefulWidget {
  const _LibrarySheet({required this.state});
  final AppState state;

  @override
  State<_LibrarySheet> createState() => _LibrarySheetState();
}

class _LibrarySheetState extends State<_LibrarySheet> {
  static int _pack = 0;
  String _query = '';
  final _debounce = Debouncer(const Duration(milliseconds: 250));
  List<({String name, String svg})> _icons = [];
  String? _error;

  @override
  void initState() {
    super.initState();
    _search();
  }

  @override
  void dispose() {
    _debounce.dispose();
    super.dispose();
  }

  void _search() {
    try {
      _icons = Engine.instance.iconSearch(_pack, _query, 240);
      _error = null;
    } catch (e) {
      _icons = [];
      _error = engineError(e);
    }
    setState(() {});
  }

  @override
  Widget build(BuildContext context) {
    final packs = widget.state.strings('packs');
    return Column(crossAxisAlignment: CrossAxisAlignment.stretch, children: [
      _title('Icon library'),
      Padding(
        padding: const EdgeInsets.symmetric(horizontal: 16),
        child: Row(children: [
          Expanded(
            child: TextField(
              decoration: const InputDecoration(hintText: 'Search icons', prefixIcon: Icon(Icons.search)),
              onChanged: (v) {
                _query = v;
                _debounce(_search);
              },
            ),
          ),
          const SizedBox(width: 10),
          DropdownButton<int>(
            value: _pack,
            dropdownColor: raised,
            borderRadius: BorderRadius.circular(12),
            underline: const SizedBox(),
            items: [for (final (i, p) in packs.indexed) DropdownMenuItem(value: i, child: Text(p))],
            onChanged: (v) {
              _pack = v ?? 0;
              _search();
            },
          ),
        ]),
      ),
      const SizedBox(height: 12),
      if (_error != null) Padding(padding: const EdgeInsets.all(16), child: Text(_error!, style: const TextStyle(color: danger))),
      if (_error == null && _icons.isEmpty) const Padding(padding: EdgeInsets.all(24), child: Text('No icons match.', textAlign: TextAlign.center, style: TextStyle(color: muted))),
      Expanded(
        child: GridView.builder(
          padding: const EdgeInsets.fromLTRB(16, 0, 16, 24),
          gridDelegate: const SliverGridDelegateWithMaxCrossAxisExtent(maxCrossAxisExtent: 64, mainAxisSpacing: 8, crossAxisSpacing: 8),
          itemCount: _icons.length,
          itemBuilder: (context, i) {
            final icon = _icons[i];
            return Tooltip(
              message: icon.name,
              child: Material(
                color: Colors.white,
                borderRadius: BorderRadius.circular(12),
                child: InkWell(
                  borderRadius: BorderRadius.circular(12),
                  onTap: () {
                    if (widget.state.addSvg(icon.svg)) Navigator.pop(context);
                  },
                  child: Padding(
                    padding: const EdgeInsets.all(12),
                    child: SvgPicture.string(icon.svg, errorBuilder: (_, _, _) => const Icon(Icons.broken_image_outlined, color: Colors.black38)),
                  ),
                ),
              ),
            );
          },
        ),
      ),
    ]);
  }
}

// ---------------------------------------------------------------- settings

Future<void> showSettingsSheet(BuildContext context, AppState s) => _sheet(
      context,
      (context) => ListenableBuilder(
        listenable: s,
        builder: (context, _) => SafeArea(
          child: Column(mainAxisSize: MainAxisSize.min, crossAxisAlignment: CrossAxisAlignment.stretch, children: [
            _title('Settings'),
            ListTile(
              title: const Text('Stretch'),
              subtitle: const Text('Repeats each column: longer, bolder labels. ×1 is native 200 dpi.', style: TextStyle(color: muted)),
              trailing: SegmentedButton<int>(
                showSelectedIcon: false,
                segments: [for (final v in [1, 2, 3, 4]) ButtonSegment(value: v, label: Text('×$v'))],
                selected: {s.stretch},
                onSelectionChanged: (v) => s.setPreferences(stretch: v.first),
              ),
            ),
            ListTile(
              title: const Text('Scan time'),
              subtitle: Text('${s.scanSeconds} seconds', style: const TextStyle(color: muted)),
              trailing: SizedBox(
                width: 170,
                child: Slider(value: s.scanSeconds.toDouble(), min: 2, max: 30, divisions: 28, onChanged: (v) => s.setPreferences(scanSeconds: v.round())),
              ),
            ),
            SwitchListTile(
              title: const Text('Only genuine LetraTags'),
              subtitle: const Text('Ignore printers whose Bluetooth address is not from a known LetraTag chip vendor.', style: TextStyle(color: muted)),
              value: s.ensureMac,
              onChanged: (v) => s.setPreferences(ensureMac: v),
            ),
            const SizedBox(height: 12),
          ]),
        ),
      ),
    );

// ---------------------------------------------------------------- files

/// Picks a file and reads it as text, refusing anything over [maxBytes].
Future<String?> _pickText(AppState s, int maxBytes, String tooLarge, {Encoding? fallback}) async {
  final PlatformFile? file;
  try {
    file = await FilePicker.pickFile(type: FileType.any);
  } catch (e) {
    s.notify(Notice('Could not open file', e.toString(), error: true));
    return null;
  }
  if (file == null) return null;
  try {
    if (await file.xFile.length() > maxBytes) throw tooLarge;
    final bytes = await file.xFile.readAsBytes();
    try {
      return utf8.decode(bytes);
    } on FormatException {
      if (fallback == null) rethrow;
      return fallback.decode(bytes);
    }
  } on FormatException {
    s.notify(Notice('Could not open file', 'The file is not text.', error: true));
  } catch (e) {
    s.notify(Notice('Could not open file', e.toString(), error: true));
  }
  return null;
}

Future<void> openLabelFile(BuildContext context, AppState s) async {
  final text = await _pickText(s, _maxLabelFileBytes, 'The label file exceeds the 1 MB size limit.');
  if (text == null) return;
  try {
    s.replace(Engine.instance.parseFile(text), title: 'Label opened');
  } catch (e) {
    s.notify(Notice('Could not open label', engineError(e), error: true));
  }
}

/// Loads the values of a series from a CSV or text file.
Future<void> openList(AppState s) async {
  // Spreadsheets on Windows still export Latin-1 by default.
  final text = await _pickText(s, _maxLabelFileBytes, 'The list must be 1 MB or smaller.', fallback: latin1);
  if (text != null) s.setBatch(() => s.listText = text);
}

Future<void> importSvg(BuildContext context, AppState s) async {
  final text = await _pickText(s, _maxSvgBytes, 'SVG files must be 256 KB or smaller.');
  if (text != null && s.addSvg(text)) s.notify(Notice('Icon added', 'It sits before your text.'));
}

({Uint8List bytes, String name})? _labelFile(AppState s) {
  try {
    final bytes = Uint8List.fromList(utf8.encode(Engine.instance.serializeFile(s.label)));
    return (bytes: bytes, name: Engine.instance.summary(s.label).fileName);
  } catch (e) {
    s.notify(Notice('Could not save', engineError(e), error: true));
    return null;
  }
}

Future<void> saveLabelFile(BuildContext context, AppState s) async {
  final file = _labelFile(s);
  if (file == null) return;
  try {
    final uri = await FilePicker.saveFile(fileName: file.name, bytes: file.bytes, mimeType: 'application/json', dialogTitle: 'Save label');
    if (uri != null) s.notify(Notice('Label saved', file.name));
  } catch (e) {
    s.notify(Notice('Could not save', e.toString(), error: true));
  }
}

/// Sends the label as a link that opens it in the recipient's TapeCraft.
Future<void> shareLabelLink(AppState s) async {
  try {
    final link = Engine.instance.toLink(s.label);
    // Many messengers do not make tapecraft:// tappable, so say what else works.
    await SharePlus.instance.share(ShareParams(
      text: 'TapeCraft label “${s.summaryOf(s.label)}”\nTap the link, or copy this message and choose “Paste link” in TapeCraft:\n$link',
      subject: s.summaryOf(s.label),
    ));
  } catch (e) {
    s.notify(Notice('Could not share', engineError(e), error: true));
  }
}

Future<void> pasteLink(AppState s) async => s.openLink((await Clipboard.getData(Clipboard.kTextPlain))?.text ?? '');

Future<void> shareLabelFile(BuildContext context, AppState s) async {
  final file = _labelFile(s);
  if (file == null) return;
  try {
    await SharePlus.instance.share(ShareParams(
      files: [XFile.fromData(file.bytes, mimeType: 'application/json', name: file.name)],
      fileNameOverrides: [file.name],
      subject: s.summaryOf(s.label),
    ));
  } catch (e) {
    s.notify(Notice('Could not share', e.toString(), error: true));
  }
}
