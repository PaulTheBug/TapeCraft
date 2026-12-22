// Exercises the Dart bindings against the real Rust engine built for the host:
//   cargo build -p tapecraft-ffi --release && flutter test
// (LD_LIBRARY_PATH must contain target/release; see README).
import 'package:flutter_test/flutter_test.dart';
import 'package:tapecraft/engine.dart';

void main() {
  final e = Engine.instance;
  final catalog = e.catalog();
  final label = {...(catalog['defaultLabel'] as Map<String, dynamic>), 'line1': 'HALLO'};

  test('renders a preview strip', () {
    final r = e.render(label, 2, '2026-12-19');
    expect(r.height, catalog['tapeHeight']);
    expect(r.rgba.length, r.width * r.height * 4);
    expect(r.lengthMm, greaterThan(8));
  });

  test('builds a print job with header and chunks', () {
    final writes = e.printJob(label, 2, '2026-12-19');
    expect(writes.first.sublist(0, 4), [255, 240, 18, 52]);
    expect(writes.length, greaterThan(1));
    expect(writes.skip(1).every((w) => w.length <= 503), isTrue);
  });

  test('round-trips label files and rejects bad input', () {
    final file = e.serializeFile(label);
    expect(e.parseFile(file)['line1'], 'HALLO');
    expect(() => e.parseFile('{'), throwsA(isA<EngineException>()));
    expect(e.summary(label).fileName, 'HALLO.tapecraft.json');
  });

  test('templates, icons and replies', () {
    expect(e.applyTemplate(label, 0)['line1'], 'HELLO');
    final icons = e.iconSearch(0, 'arrow right', 5);
    expect(icons, isNotEmpty);
    e.checkSvg(icons.first.svg);
    expect(() => e.checkSvg('<nope'), throwsA(isA<EngineException>()));
    expect(e.parseReply([27, 82, 1], true).status, PrintStatus.pending);
    expect(e.parseReply([27, 82, 7], false).status, PrintStatus.noCassette);
    expect(e.isEspressif('DC:54:75:12:34:56'), isTrue);
  });
}
