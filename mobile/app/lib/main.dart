// TapeCraft for Android — a phone-first label studio for the DYMO LetraTag 200B.
import 'dart:async';

import 'package:material_ui/material_ui.dart';
import 'package:flutter/services.dart';
import 'package:flutter_svg/flutter_svg.dart';

import 'sheets.dart';
import 'state.dart';
import 'theme.dart';
import 'widgets.dart';

Future<void> main() async {
  WidgetsFlutterBinding.ensureInitialized();
  final state = await AppState.load();
  runApp(TapeCraftApp(state: state));
}

class TapeCraftApp extends StatelessWidget {
  const TapeCraftApp({super.key, required this.state});
  final AppState state;

  @override
  Widget build(BuildContext context) => MaterialApp(
        title: 'TapeCraft',
        debugShowCheckedModeBanner: false,
        theme: buildTheme(),
        home: HomeScreen(state: state),
      );
}

class HomeScreen extends StatefulWidget {
  const HomeScreen({super.key, required this.state});
  final AppState state;

  @override
  State<HomeScreen> createState() => _HomeScreenState();
}

/// `tapecraft://` links from the platform, see MainActivity.kt.
const _links = MethodChannel('tapecraft/links');

class _HomeScreenState extends State<HomeScreen> with WidgetsBindingObserver {
  AppState get s => widget.state;
  late final StreamSubscription<Notice> _notices;

  @override
  void initState() {
    super.initState();
    WidgetsBinding.instance.addObserver(this);
    _notices = s.notices.stream.listen(_showNotice);
    _links.setMethodCallHandler((call) async {
      if (call.method == 'open') _openLink(call.arguments as String);
    });
    unawaited(_openFirstLink());
  }

  @override
  void dispose() {
    WidgetsBinding.instance.removeObserver(this);
    _links.setMethodCallHandler(null);
    _notices.cancel();
    super.dispose();
  }

  @override
  void didChangeAppLifecycleState(AppLifecycleState lifecycle) {
    if (lifecycle == AppLifecycleState.paused) s.flush();
  }

  /// The link the app was started with, if any.
  Future<void> _openFirstLink() async {
    try {
      final link = await _links.invokeMethod<String>('takeFirst');
      if (link != null) _openLink(link);
    } on MissingPluginException {
      // No platform side, as in tests.
    }
  }

  void _openLink(String link) {
    if (!mounted) return;
    // Show the label, not a sheet that was left open.
    Navigator.of(context).popUntil((route) => route.isFirst);
    s.openLink(link);
  }

  void _showNotice(Notice n) {
    final color = n.error ? danger : (n.warning ? warning : accent);
    ScaffoldMessenger.of(context)
      ..hideCurrentSnackBar()
      ..showSnackBar(SnackBar(
        behavior: SnackBarBehavior.floating,
        persist: false,
        duration: Duration(seconds: n.undo == null ? 4 : 8),
        action: n.undo == null ? null : SnackBarAction(label: 'Undo', onPressed: n.undo!),
        content: Row(children: [
          Icon(n.error || n.warning ? Icons.error_outline : Icons.check_circle_outline, color: color),
          const SizedBox(width: 12),
          Expanded(
            child: Column(crossAxisAlignment: CrossAxisAlignment.start, mainAxisSize: MainAxisSize.min, children: [
              Text(n.title, style: const TextStyle(fontWeight: FontWeight.bold)),
              Text(n.detail, style: const TextStyle(color: muted, fontSize: 13)),
            ]),
          ),
        ]),
      ));
  }

  Future<void> _print() async {
    HapticFeedback.mediumImpact();
    if (!s.hasPrinter) {
      await showPrinterSheet(context, s);
      if (!s.hasPrinter) return;
    }
    await s.print();
  }

  @override
  Widget build(BuildContext context) {
    return ListenableBuilder(
      listenable: s,
      builder: (context, _) => Scaffold(
        appBar: AppBar(
          titleSpacing: 16,
          title: Row(children: [
            SvgPicture.asset('assets/tapecraft-mark.svg', width: 28, height: 28),
            const SizedBox(width: 10),
            const Text('TapeCraft', style: TextStyle(fontWeight: FontWeight.bold, fontSize: 20)),
          ]),
          actions: [
            PrinterChip(state: s, onTap: () => showPrinterSheet(context, s)),
            PopupMenuButton<String>(
              icon: const Icon(Icons.more_vert),
              onSelected: (v) => switch (v) {
                'open' => openLabelFile(context, s),
                'save' => saveLabelFile(context, s),
                'link' => shareLabelLink(s),
                'paste' => pasteLink(s),
                'share' => shareLabelFile(context, s),
                'templates' => showTemplateSheet(context, s),
                'settings' => showSettingsSheet(context, s),
                _ => null,
              },
              itemBuilder: (_) => const [
                PopupMenuItem(value: 'templates', child: ListTile(leading: Icon(Icons.dashboard_customize_outlined), title: Text('Templates'))),
                PopupMenuItem(value: 'link', child: ListTile(leading: Icon(Icons.link), title: Text('Share as link'))),
                PopupMenuItem(value: 'paste', child: ListTile(leading: Icon(Icons.content_paste), title: Text('Paste link'))),
                PopupMenuItem(value: 'open', child: ListTile(leading: Icon(Icons.folder_open_outlined), title: Text('Open label'))),
                PopupMenuItem(value: 'save', child: ListTile(leading: Icon(Icons.save_outlined), title: Text('Save label'))),
                PopupMenuItem(value: 'share', child: ListTile(leading: Icon(Icons.share_outlined), title: Text('Share as file'))),
                PopupMenuItem(value: 'settings', child: ListTile(leading: Icon(Icons.settings_outlined), title: Text('Settings'))),
              ],
            ),
          ],
        ),
        body: Column(children: [
          TapePreview(state: s),
          const Divider(height: 1),
          Expanded(child: Editor(state: s)),
        ]),
        bottomNavigationBar: PrintBar(state: s, onPrint: _print),
      ),
    );
  }
}
