// Main-screen building blocks: tape preview, editor sections and print bar.
import 'dart:async';
import 'dart:ui' as ui;

import 'package:material_ui/material_ui.dart';
import 'package:flutter/services.dart';
import 'package:flutter_svg/flutter_svg.dart';

import 'engine.dart';
import 'quantity.dart';
import 'sheets.dart';
import 'state.dart';
import 'theme.dart';

class PrinterChip extends StatelessWidget {
  const PrinterChip({super.key, required this.state, required this.onTap});
  final AppState state;
  final VoidCallback onTap;

  @override
  Widget build(BuildContext context) {
    final (color, label) = switch (state.linkState) {
      LinkState.online => (accent, state.printer?.name ?? 'Printer'),
      LinkState.connecting => (warning, 'Connecting…'),
      LinkState.offline => (muted, state.savedPrinter != null ? 'Offline' : 'No printer'),
    };
    return Padding(
      padding: const EdgeInsets.symmetric(vertical: 10),
      child: ActionChip(
        avatar: Icon(state.linkState == LinkState.online ? Icons.bluetooth_connected : Icons.bluetooth, size: 18, color: color),
        label: ConstrainedBox(constraints: const BoxConstraints(maxWidth: 110), child: Text(label, overflow: TextOverflow.ellipsis, style: const TextStyle(fontSize: 13))),
        onPressed: onTap,
      ),
    );
  }
}

/// The label as it will print, on its tape colour, at true pixel resolution.
class TapePreview extends StatefulWidget {
  const TapePreview({super.key, required this.state});
  final AppState state;

  @override
  State<TapePreview> createState() => _TapePreviewState();
}

class _TapePreviewState extends State<TapePreview> {
  ui.Image? _image;
  RenderedLabel? _source;

  @override
  void dispose() {
    _image?.dispose();
    super.dispose();
  }

  void _decode(RenderedLabel r) {
    _source = r;
    ui.decodeImageFromPixels(r.rgba, r.width, r.height, ui.PixelFormat.rgba8888, (image) {
      if (!mounted || _source != r) {
        image.dispose();
        return;
      }
      setState(() {
        _image?.dispose();
        _image = image;
      });
    });
  }

  @override
  Widget build(BuildContext context) {
    final s = widget.state;
    final r = s.preview;
    if (r != null && r != _source) _decode(r);
    final image = _image;
    const height = 96.0;
    return Container(
      color: const Color(0xFF101216),
      padding: const EdgeInsets.fromLTRB(16, 14, 16, 12),
      child: Column(crossAxisAlignment: CrossAxisAlignment.stretch, children: [
        SizedBox(
          height: height,
          child: image == null
              ? const Center(child: CircularProgressIndicator())
              : LayoutBuilder(builder: (context, box) {
                  final width = height * image.width * s.stretch / image.height;
                  final tape = Container(
                    decoration: BoxDecoration(boxShadow: [BoxShadow(color: Colors.black.withValues(alpha: 0.5), blurRadius: 14, offset: const Offset(0, 6))]),
                    child: RawImage(image: image, width: width, height: height, fit: BoxFit.fill, filterQuality: FilterQuality.none),
                  );
                  return width <= box.maxWidth
                      ? Center(child: tape)
                      : SingleChildScrollView(scrollDirection: Axis.horizontal, child: tape);
                }),
        ),
        const SizedBox(height: 10),
        Row(children: [
          const Icon(Icons.straighten, size: 15, color: muted),
          const SizedBox(width: 6),
          Text(r == null ? '' : '12 mm tape · ≈ ${r.lengthMm} mm long · ×${s.stretch}', style: const TextStyle(color: muted, fontSize: 12.5)),
          if (s.renderError != null) ...[
            const Spacer(),
            Flexible(child: Text(s.renderError!, style: const TextStyle(color: danger, fontSize: 12), overflow: TextOverflow.ellipsis)),
          ],
        ]),
      ]),
    );
  }
}

class PrintBar extends StatelessWidget {
  const PrintBar({super.key, required this.state, required this.onPrint});
  final AppState state;
  final VoidCallback onPrint;

  @override
  Widget build(BuildContext context) {
    final printing = state.printing;
    final problem = state.plan.error;
    final many = printing != null && printing.labels > 1;
    final status = switch ((printing, state.linkState)) {
      (final p?, _) => '${many ? 'Label ${p.label} of ${p.labels} · ' : ''}'
          '${state.stopping ? 'Stopping after this one…' : p.sent < p.chunks ? 'Sending…' : 'Printing…'}',
      _ when problem != null => problem,
      (null, LinkState.online) => 'Ready · ${state.printer?.name ?? ''}',
      (null, LinkState.connecting) => 'Connecting to printer…',
      (null, LinkState.offline) => state.savedPrinter != null ? 'Printer offline — will reconnect' : 'Tap Print to find your LetraTag',
    };
    return Container(
      decoration: const BoxDecoration(color: surface, border: Border(top: BorderSide(color: line))),
      child: SafeArea(
        top: false,
        child: Padding(
          padding: const EdgeInsets.fromLTRB(16, 10, 16, 10),
          child: Row(children: [
            Expanded(
              child: Column(mainAxisSize: MainAxisSize.min, crossAxisAlignment: CrossAxisAlignment.start, children: [
                Text(status, style: TextStyle(color: printing == null && problem != null ? danger : muted, fontSize: 13), maxLines: 2, overflow: TextOverflow.ellipsis),
                if (printing != null) ...[
                  const SizedBox(height: 8),
                  ClipRRect(
                    borderRadius: BorderRadius.circular(4),
                    child: LinearProgressIndicator(value: printing.chunks == 0 ? null : printing.sent / printing.chunks, minHeight: 6),
                  ),
                ],
              ]),
            ),
            const SizedBox(width: 12),
            FilledButton.icon(
              onPressed: many ? (state.stopping ? null : state.stopPrinting) : (printing == null && problem == null ? onPrint : null),
              icon: Icon(many ? Icons.stop : Icons.print),
              label: Text(
                many ? 'Stop' : (state.labelCount > 1 ? 'Print ${state.labelCount}' : 'Print'),
                style: const TextStyle(fontWeight: FontWeight.bold, fontSize: 16),
              ),
              style: FilledButton.styleFrom(minimumSize: const Size(132, 52), shape: RoundedRectangleBorder(borderRadius: BorderRadius.circular(14))),
            ),
          ]),
        ),
      ),
    );
  }
}

class Section extends StatelessWidget {
  const Section(this.title, this.child, {super.key, this.trailing});
  final String title;
  final Widget child;
  final Widget? trailing;

  @override
  Widget build(BuildContext context) => Card(
        child: Padding(
          padding: const EdgeInsets.fromLTRB(16, 14, 16, 16),
          child: Column(crossAxisAlignment: CrossAxisAlignment.stretch, children: [
            Row(children: [
              Text(title.toUpperCase(), style: const TextStyle(color: muted, fontSize: 12, fontWeight: FontWeight.bold, letterSpacing: 1.1)),
              const Spacer(),
              ?trailing,
            ]),
            const SizedBox(height: 12),
            child,
          ]),
        ),
      );
}

/// A text field bound to one label key that follows outside changes (templates, opened files).
class LabelField extends StatefulWidget {
  LabelField({required this.state, required this.field, required this.hint, this.maxLength = 2048}) : super(key: ValueKey(field));
  final AppState state;
  final String field, hint;
  final int maxLength;

  @override
  State<LabelField> createState() => _LabelFieldState();
}

class _LabelFieldState extends State<LabelField> {
  late final _controller = TextEditingController(text: widget.state.label[widget.field] as String);

  final _focus = FocusNode();

  @override
  void initState() {
    super.initState();
    _controller.addListener(_reportCursor);
    _focus.addListener(_reportCursor);
  }

  /// Remembers where the user is typing, also while a sheet has the focus.
  void _reportCursor() {
    if (_focus.hasFocus && _controller.selection.isValid) {
      widget.state.cursor = (field: widget.field, selection: _controller.selection);
    }
  }

  @override
  void dispose() {
    _focus.dispose();
    _controller.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final value = widget.state.label[widget.field] as String;
    if (_controller.text != value) {
      final cursor = widget.state.cursor;
      final known = cursor != null && cursor.field == widget.field && cursor.selection.end <= value.length;
      _controller.value = TextEditingValue(text: value, selection: known ? cursor.selection : TextSelection.collapsed(offset: value.length));
    }
    return TextField(
      controller: _controller,
      focusNode: _focus,
      decoration: InputDecoration(hintText: widget.hint, counterText: ''),
      maxLength: widget.maxLength,
      textCapitalization: TextCapitalization.characters,
      style: const TextStyle(fontSize: 17),
      onChanged: (v) => widget.state.set(widget.field, v),
    );
  }
}

class Editor extends StatelessWidget {
  const Editor({super.key, required this.state});
  final AppState state;

  @override
  Widget build(BuildContext context) {
    final s = state;
    final l = s.label;
    const gap = SizedBox(height: 12);

    Widget segmented(String key, String catalogKey, {Map<String, IconData>? icons}) => SegmentedButton<String>(
          showSelectedIcon: false,
          style: SegmentedButton.styleFrom(visualDensity: VisualDensity.comfortable, selectedBackgroundColor: accent.withValues(alpha: 0.18), selectedForegroundColor: accent),
          segments: [
            for (final o in s.options(catalogKey))
              ButtonSegment(
                value: o['id'] as String,
                label: icons == null ? Text(o['label'] as String) : null,
                icon: icons == null ? null : Icon(icons[o['id']]),
                tooltip: o['label'] as String,
              ),
          ],
          selected: {l[key] as String},
          onSelectionChanged: (v) {
            HapticFeedback.selectionClick();
            s.set(key, v.first);
          },
        );

    Widget toggle(String key, IconData icon, String tip) => FilterChip(
          avatar: Icon(icon, size: 18, color: l[key] == true ? accent : muted),
          label: Text(tip),
          selected: l[key] == true,
          onSelected: (_) => s.toggle(key),
        );

    final sections = <Widget>[
      SizedBox(width: double.infinity, child: segmented('mode', 'modes')),
      if (s.isCode)
        Section(
          l['mode'] == 'qr' ? 'QR code' : 'Barcode',
          Column(crossAxisAlignment: CrossAxisAlignment.start, children: [
            LabelField(state: s, field: 'barcode', hint: 'Text to encode', maxLength: 4096),
            const SizedBox(height: 8),
            Text(
              s.plan.warning ??
                  (l['mode'] == 'qr'
                      ? 'Up to 17 characters, or 25 if only capitals and digits. The code must print square to scan; if it comes out wide, set Stretch to ×1 in the settings.'
                      : 'Code 128: letters without accents, digits and punctuation.'),
              style: TextStyle(color: s.plan.warning == null ? muted : warning, fontSize: 12.5),
            ),
          ]),
        )
      else ...[
        Section(
          'Text',
          Column(crossAxisAlignment: CrossAxisAlignment.stretch, children: [
            LabelField(state: s, field: 'line1', hint: 'Your label text'),
            if (l['twoLines'] == true) ...[gap, LabelField(state: s, field: 'line2', hint: 'Second line')],
            SwitchListTile(
              contentPadding: EdgeInsets.zero,
              title: const Text('Two lines'),
              value: l['twoLines'] == true,
              onChanged: (v) => s.set('twoLines', v),
            ),
          ]),
        ),
        Section(
          'Typography',
          Column(crossAxisAlignment: CrossAxisAlignment.stretch, children: [
            DropdownButtonFormField<String>(
              initialValue: l['fontFamily'] as String,
              key: ValueKey(l['fontFamily']),
              decoration: const InputDecoration(prefixIcon: Icon(Icons.font_download_outlined)),
              borderRadius: BorderRadius.circular(12),
              dropdownColor: raised,
              items: [for (final f in s.options('families')) DropdownMenuItem(value: f['id'] as String, child: Text(f['label'] as String))],
              onChanged: (v) => v == null ? null : s.set('fontFamily', v),
            ),
            gap,
            segmented('font', 'sizes'),
            gap,
            Wrap(spacing: 8, runSpacing: 8, children: [
              toggle('bold', Icons.format_bold, 'Bold'),
              toggle('underline', Icons.format_underline, 'Underline'),
              toggle('outline', Icons.border_color_outlined, 'Outline'),
              toggle('invert', Icons.invert_colors, 'Invert'),
            ]),
            gap,
            segmented('align', 'aligns', icons: {'left': Icons.format_align_left, 'center': Icons.format_align_center, 'right': Icons.format_align_right}),
          ]),
        ),
        Section(
          'Frame',
          SizedBox(
            height: 40,
            child: ListView(scrollDirection: Axis.horizontal, children: [
              for (final f in s.options('frames'))
                Padding(
                  padding: const EdgeInsets.only(right: 8),
                  child: ChoiceChip(label: Text(f['label'] as String), selected: l['frame'] == f['id'], onSelected: (_) => s.set('frame', f['id'] as String)),
                ),
            ]),
          ),
        ),
        Section(
          'Symbols & icons',
          Column(crossAxisAlignment: CrossAxisAlignment.stretch, children: [
            Wrap(spacing: 6, runSpacing: 6, children: [
              for (final sym in s.strings('symbols'))
                SizedBox(
                  width: 42,
                  height: 42,
                  child: ChoiceChip(
                    padding: EdgeInsets.zero,
                    labelPadding: EdgeInsets.zero,
                    label: SizedBox(width: 40, child: Text(sym, textAlign: TextAlign.center, style: const TextStyle(fontSize: 17))),
                    selected: false,
                    onSelected: (_) => s.insert(sym),
                  ),
                ),
            ]),
            gap,
            Wrap(spacing: 8, runSpacing: 8, children: [
              ActionChip(avatar: const Icon(Icons.emoji_emotions_outlined, size: 18), label: const Text('Emoji'), onPressed: () => showEmojiSheet(context, s)),
              ActionChip(avatar: const Icon(Icons.collections_outlined, size: 18), label: const Text('Icon library'), onPressed: () => showLibrarySheet(context, s)),
              ActionChip(avatar: const Icon(Icons.upload_file, size: 18), label: const Text('Import SVG'), onPressed: () => importSvg(context, s)),
            ]),
            if (s.customSvgs.isNotEmpty) ...[
              gap,
              Wrap(spacing: 8, runSpacing: 8, children: [
                for (final (i, svg) in s.customSvgs.indexed)
                  InputChip(
                    backgroundColor: Colors.white,
                    avatar: SvgPicture.string(svg, width: 20, height: 20, errorBuilder: (_, _, _) => const Icon(Icons.error_outline, color: danger, size: 18)),
                    label: Text('[SVG ${i + 1}]', style: const TextStyle(color: Colors.black)),
                    deleteIconColor: Colors.black54,
                    onPressed: () => s.insert('[SVG ${i + 1}]'),
                    onDeleted: () => s.removeSvg(i),
                  ),
              ]),
              const SizedBox(height: 8),
              const Text('Icons sit before the text. Tap one to place it inline as [SVG n].', style: TextStyle(color: muted, fontSize: 12.5)),
            ],
          ]),
        ),
      ],
      QuantitySection(state: s),
      Section(
        'Tape',
        Wrap(spacing: 12, runSpacing: 12, children: [
          for (final t in s.options('tapes'))
            Tooltip(
              message: t['label'] as String,
              child: InkResponse(
                onTap: () => s.set('tape', t['id'] as String),
                child: AnimatedContainer(
                  duration: const Duration(milliseconds: 150),
                  width: 40,
                  height: 40,
                  decoration: BoxDecoration(
                    color: Color.fromARGB(255, (t['paper'] as List)[0] as int, (t['paper'] as List)[1] as int, (t['paper'] as List)[2] as int),
                    shape: BoxShape.circle,
                    border: Border.all(color: l['tape'] == t['id'] ? accent : line, width: l['tape'] == t['id'] ? 3 : 1),
                  ),
                ),
              ),
            ),
        ]),
      ),
      Section(
        'Extras',
        Column(children: [
          if (!s.isCode)
            SwitchListTile(
              contentPadding: EdgeInsets.zero,
              title: const Text("Add today's date"),
              subtitle: Text(AppState.today(), style: const TextStyle(color: muted)),
              value: l['date'] == true,
              onChanged: (v) => s.set('date', v),
            ),
          Row(children: [
            const Text('Padding'),
            Expanded(
              child: Slider(
                value: (l['padding'] as num).toDouble(),
                max: (s.catalog['maxPadding'] as num).toDouble(),
                divisions: (s.catalog['maxPadding'] as num).toInt(),
                label: '${l['padding']}',
                onChanged: (v) => s.set('padding', v.round()),
              ),
            ),
            SizedBox(width: 20, child: Text('${l['padding']}', style: const TextStyle(fontWeight: FontWeight.bold))),
          ]),
        ]),
      ),
      if (s.history.isNotEmpty)
        Section(
          'Recent',
          Wrap(spacing: 8, runSpacing: 8, children: [
            for (final h in s.history) ActionChip(avatar: const Icon(Icons.history, size: 16), label: Text(s.summaryOf(h)), onPressed: () => s.replace(h, title: 'Label loaded')),
          ]),
        ),
    ];

    return ListView.separated(
      padding: const EdgeInsets.fromLTRB(12, 12, 12, 24),
      keyboardDismissBehavior: ScrollViewKeyboardDismissBehavior.onDrag,
      itemCount: sections.length,
      separatorBuilder: (_, _) => const SizedBox(height: 12),
      itemBuilder: (_, i) => sections[i],
    );
  }
}

/// Keeps a value-listening rebuild cheap for debounced search fields.
class Debouncer {
  Debouncer(this.delay);
  final Duration delay;
  Timer? _timer;
  void call(VoidCallback f) {
    _timer?.cancel();
    _timer = Timer(delay, f);
  }

  void dispose() => _timer?.cancel();
}

String engineError(Object e) => e is EngineException ? e.message : e.toString();
