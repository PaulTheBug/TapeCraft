package app.tapecraft.tapecraft

import android.content.Intent
import android.os.Bundle
import io.flutter.embedding.android.FlutterActivity
import io.flutter.embedding.engine.FlutterEngine
import io.flutter.plugin.common.MethodChannel

/** Hands `tapecraft://` links to Dart: the first one on request, later ones as they arrive. */
class MainActivity : FlutterActivity() {
    private var channel: MethodChannel? = null
    private var firstLink: String? = null

    override fun onCreate(savedInstanceState: Bundle?) {
        // A restored activity still carries the link it was once opened with.
        if (savedInstanceState == null) firstLink = linkOf(intent)
        super.onCreate(savedInstanceState)
    }

    override fun configureFlutterEngine(flutterEngine: FlutterEngine) {
        super.configureFlutterEngine(flutterEngine)
        channel = MethodChannel(flutterEngine.dartExecutor.binaryMessenger, "tapecraft/links").apply {
            setMethodCallHandler { call, result ->
                if (call.method == "takeFirst") {
                    result.success(firstLink)
                    firstLink = null
                } else {
                    result.notImplemented()
                }
            }
        }
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        linkOf(intent)?.let { channel?.invokeMethod("open", it) }
    }

    private fun linkOf(intent: Intent): String? {
        // Reopening the app from the recents list repeats its last intent.
        val repeated = intent.flags and Intent.FLAG_ACTIVITY_LAUNCHED_FROM_HISTORY != 0
        return if (intent.action == Intent.ACTION_VIEW && !repeated) intent.dataString else null
    }
}
