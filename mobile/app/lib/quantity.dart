// How many labels to print: copies, numbered series and lists of values.
import 'package:material_ui/material_ui.dart';

import 'sheets.dart';
import 'state.dart';
import 'theme.dart';
import 'widgets.dart';

class QuantitySection extends StatelessWidget {
  const QuantitySection({super.key, required this.state});
  final AppState state;

  @override
  Widget build(BuildContext context) {
    final s = state;
    const gap = SizedBox(height: 12);
    final error = s.plan.error;
    return Section(
      'Quantity',
      Column(crossAxisAlignment: CrossAxisAlignment.stretch, children: [
        SegmentedButton<SeriesKind>(
          showSelectedIcon: false,
          style: SegmentedButton.styleFrom(visualDensity: VisualDensity.comfortable, selectedBackgroundColor: accent.withValues(alpha: 0.18), selectedForegroundColor: accent),
          segments: const [
            ButtonSegment(value: SeriesKind.single, label: Text('One label')),
            ButtonSegment(value: SeriesKind.numbers, label: Text('Numbers')),
            ButtonSegment(value: SeriesKind.list, label: Text('List')),
          ],
          selected: {s.series},
          onSelectionChanged: (v) => s.setBatch(() => s.series = v.first),
        ),
        if (s.series == SeriesKind.numbers) ...[
          gap,
          Row(children: [
            Expanded(child: BatchField(value: s.numbersFrom, label: 'First', number: true, onChanged: (v) => s.setBatch(() => s.numbersFrom = v))),
            const SizedBox(width: 12),
            Expanded(child: BatchField(value: s.numbersTo, label: 'Last', number: true, onChanged: (v) => s.setBatch(() => s.numbersTo = v))),
          ]),
        ],
        if (s.series == SeriesKind.list) ...[
          gap,
          BatchField(value: s.listText, label: 'One label per line', lines: 5, onChanged: (v) => s.setBatch(() => s.listText = v)),
          SwitchListTile(
            contentPadding: EdgeInsets.zero,
            title: const Text('First line is a heading'),
            value: s.listHeader,
            onChanged: (v) => s.setBatch(() => s.listHeader = v),
          ),
        ],
        if (s.series != SeriesKind.single) ...[
          gap,
          Wrap(spacing: 8, runSpacing: 8, children: [
            ActionChip(
              avatar: const Icon(Icons.data_object, size: 18),
              label: Text('Insert ${s.catalog['placeholder']}'),
              onPressed: () => s.insert(s.catalog['placeholder'] as String),
            ),
            if (s.series == SeriesKind.list) ActionChip(avatar: const Icon(Icons.upload_file, size: 18), label: const Text('Open CSV'), onPressed: () => openList(s)),
          ]),
          const SizedBox(height: 8),
          Text(
            error ??
                (s.series == SeriesKind.list
                    ? '{1} is the first column, {2} the second. The preview shows the first label.'
                    : 'Each number replaces {1}. The preview shows the first label.'),
            style: TextStyle(color: error == null ? muted : danger, fontSize: 12.5),
          ),
        ],
        gap,
        Row(children: [
          Expanded(child: Text(s.series == SeriesKind.single ? 'Copies' : 'Copies of each')),
          IconButton.outlined(tooltip: 'Fewer copies', onPressed: s.copies > 1 ? () => s.setBatch(() => s.copies--) : null, icon: const Icon(Icons.remove)),
          SizedBox(width: 48, child: Text('${s.copies}', textAlign: TextAlign.center, style: const TextStyle(fontWeight: FontWeight.bold, fontSize: 17))),
          IconButton.outlined(tooltip: 'More copies', onPressed: s.copies < s.maxLabels ? () => s.setBatch(() => s.copies++) : null, icon: const Icon(Icons.add)),
        ]),
      ]),
    );
  }
}

/// A text field for a print setting that follows outside changes (an opened CSV file).
class BatchField extends StatefulWidget {
  const BatchField({super.key, required this.value, required this.label, required this.onChanged, this.number = false, this.lines = 1});
  final String value, label;
  final ValueChanged<String> onChanged;
  final bool number;
  final int lines;

  @override
  State<BatchField> createState() => _BatchFieldState();
}

class _BatchFieldState extends State<BatchField> {
  late final _controller = TextEditingController(text: widget.value);

  @override
  void didUpdateWidget(BatchField old) {
    super.didUpdateWidget(old);
    if (_controller.text != widget.value) _controller.text = widget.value;
  }

  @override
  void dispose() {
    _controller.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) => TextField(
        controller: _controller,
        decoration: InputDecoration(labelText: widget.label, alignLabelWithHint: true),
        keyboardType: widget.number ? TextInputType.number : TextInputType.multiline,
        minLines: widget.lines == 1 ? null : 3,
        maxLines: widget.lines,
        onChanged: widget.onChanged,
      );
}
