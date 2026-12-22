// Visual language shared with the desktop app: calm dark surfaces, teal accent.
import 'package:material_ui/material_ui.dart';

const bg = Color(0xFF0D0E11);
const surface = Color(0xFF15171C);
const raised = Color(0xFF1C1F26);
const line = Color(0x12FFFFFF);
const textColor = Color(0xFFE9EAEE);
const muted = Color(0xFF8D929E);
const accent = Color(0xFF24C7A6);
const danger = Color(0xFFEF5A4F);
const warning = Color(0xFFF2B544);

ThemeData buildTheme() {
  final scheme = const ColorScheme.dark(
    primary: accent,
    onPrimary: bg,
    secondary: accent,
    surface: surface,
    onSurface: textColor,
    error: danger,
    surfaceContainerHighest: raised,
    outline: line,
  );
  return ThemeData(
    colorScheme: scheme,
    useMaterial3: true,
    fontFamily: 'SpaceGrotesk',
    scaffoldBackgroundColor: bg,
    appBarTheme: const AppBarTheme(backgroundColor: bg, surfaceTintColor: Colors.transparent, scrolledUnderElevation: 0),
    cardTheme: CardThemeData(
      color: surface,
      elevation: 0,
      margin: EdgeInsets.zero,
      shape: RoundedRectangleBorder(borderRadius: BorderRadius.circular(16), side: const BorderSide(color: line)),
    ),
    inputDecorationTheme: InputDecorationTheme(
      filled: true,
      fillColor: raised,
      contentPadding: const EdgeInsets.symmetric(horizontal: 14, vertical: 14),
      border: OutlineInputBorder(borderRadius: BorderRadius.circular(12), borderSide: BorderSide.none),
      focusedBorder: OutlineInputBorder(borderRadius: BorderRadius.circular(12), borderSide: const BorderSide(color: accent, width: 1.5)),
      hintStyle: const TextStyle(color: muted),
    ),
    chipTheme: ChipThemeData(
      backgroundColor: raised,
      selectedColor: accent.withValues(alpha: 0.18),
      side: const BorderSide(color: line),
      shape: RoundedRectangleBorder(borderRadius: BorderRadius.circular(10)),
      labelStyle: const TextStyle(fontFamily: 'SpaceGrotesk'),
      showCheckmark: false,
    ),
    bottomSheetTheme: const BottomSheetThemeData(backgroundColor: surface, showDragHandle: true, surfaceTintColor: Colors.transparent),
    snackBarTheme: SnackBarThemeData(backgroundColor: raised, contentTextStyle: const TextStyle(color: textColor, fontFamily: 'SpaceGrotesk'), shape: RoundedRectangleBorder(borderRadius: BorderRadius.circular(12))),
    dividerTheme: const DividerThemeData(color: line),
    popupMenuTheme: PopupMenuThemeData(color: raised, shape: RoundedRectangleBorder(borderRadius: BorderRadius.circular(12))),
  );
}
