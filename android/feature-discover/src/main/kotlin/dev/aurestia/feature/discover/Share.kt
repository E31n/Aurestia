package dev.aurestia.feature.discover

import android.content.Context
import android.content.Intent
import android.graphics.Bitmap
import android.graphics.Canvas
import android.graphics.Paint
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.*
import androidx.compose.ui.graphics.toArgb
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.core.content.FileProvider
import dev.aurestia.bridge.StatsReport
import dev.aurestia.design.Tokens
import java.io.File
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

class TotalsProvider : FileProvider()

internal data class ListeningTotals(val plays: Int, val minutes: Long, val streak: Int, val discovered: Int)

internal fun StatsReport.totals() = ListeningTotals(plays, listenedMs / 60000, streakDays, discovered)

// The renderer receives only formatted aggregate counts. No library or source metadata crosses this boundary.
private suspend fun picture(context: Context, lines: List<String>, colors: List<Int>) = withContext(Dispatchers.IO) {
    val dir = File(context.cacheDir, "listening").apply { mkdirs() }
    val file = File(dir, "totals.png")
    val image = Bitmap.createBitmap(1200, 630, Bitmap.Config.ARGB_8888)
    try {
        val canvas = Canvas(image)
        canvas.drawColor(colors[0])
        val paint = Paint(Paint.ANTI_ALIAS_FLAG)
        lines.forEachIndexed { index, line ->
            paint.color = colors[index + 1]
            paint.textSize = if (index == 1) 72f else 44f
            paint.textSize *= (1040f / paint.measureText(line).coerceAtLeast(1f)).coerceAtMost(1f)
            canvas.drawText(line, 80f, 150f + index * 150f, paint)
        }
        file.outputStream().use { check(image.compress(Bitmap.CompressFormat.PNG, 100, it)) }
    } finally { image.recycle() }
    FileProvider.getUriForFile(context, context.packageName + ".listening", file)
}

@Composable
internal fun ShareTotals(summary: String, streak: String) {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    val colors = Tokens.colors
    val label = stringResource(R.string.disc_brand)
    var failed by remember { mutableStateOf(false) }
    var busy by remember { mutableStateOf(false) }
    TextButton({
        busy = true
        failed = false
        scope.launch {
            try {
                val uri = picture(context, listOf(label, summary, streak),
                    listOf(colors.background, colors.accent, colors.ink, colors.inkMuted).map { it.toArgb() })
                val send = Intent(Intent.ACTION_SEND).setType("image/png")
                    .putExtra(Intent.EXTRA_STREAM, uri).addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
                context.startActivity(Intent.createChooser(send, null))
            } catch (cancelled: CancellationException) { throw cancelled }
            catch (_: Exception) { failed = true }
            finally { busy = false }
        }
    }, enabled = !busy) { Text(stringResource(R.string.disc_share)) }
    if (failed) Text(stringResource(R.string.disc_share_error), color = colors.danger)
}
