package dev.aurestia.aurestia

import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.grid.*
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import dev.aurestia.bridge.Route
import dev.aurestia.bridge.RouteKind
import dev.aurestia.design.*

private data class Tool(val label: Int, val icon: String, val kind: RouteKind)

private val groups = listOf(
    R.string.tools_listening to listOf(
        Tool(R.string.shell_page_queue, "playlist", RouteKind.Queue),
        Tool(R.string.shell_page_sound, "tuning-3", RouteKind.Sound),
        Tool(R.string.shell_nav_mixes, "stars-minimalistic", RouteKind.Mixes),
        Tool(R.string.shell_page_recent, "history", RouteKind.Recent),
    ),
    R.string.tools_app to listOf(
        Tool(R.string.shell_page_settings, "settings", RouteKind.Settings),
        Tool(R.string.shell_page_connect, "screencast", RouteKind.Connect),
    ),
    R.string.tools_collection to listOf(
        Tool(R.string.shell_nav_sources, "server", RouteKind.Sources),
        Tool(R.string.shell_nav_downloads, "cloud-download", RouteKind.Downloads),
        Tool(R.string.shell_page_bookmarks, "bookmark", RouteKind.Bookmarks),
        Tool(R.string.shell_page_stats, "chart-2", RouteKind.Stats),
    ),
)

@Composable
internal fun Tools(open: (Route) -> Unit) {
    val scale = LocalDensity.current.fontScale.coerceAtLeast(1f)
    LazyVerticalGrid(
        columns = GridCells.Adaptive(158.dp * scale),
        contentPadding = PaddingValues(start = 16.dp, end = 16.dp, bottom = 20.dp),
        horizontalArrangement = Arrangement.spacedBy(8.dp),
        verticalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        item(span = { GridItemSpan(maxLineSpan) }) {
            Text(stringResource(R.string.shell_more), Modifier.padding(top = 16.dp).semantics { heading() },
                style = Tokens.type.headlineLarge)
        }
        groups.forEach { (section, entries) ->
            item(span = { GridItemSpan(maxLineSpan) }) {
                Text(stringResource(section), Modifier.padding(top = 12.dp).semantics { heading() },
                    color = Tokens.colors.inkMuted, style = Tokens.type.labelLarge)
            }
            items(entries, key = { it.kind.name }) { entry ->
                Row(
                    Modifier.fillMaxWidth().heightIn(min = 60.dp).clip(Tokens.shapes.large)
                        .background(Tokens.colors.surfaceRaised)
                        .clickable(role = Role.Button) { open(entry.kind.route()) }
                        .padding(horizontal = 12.dp, vertical = 10.dp),
                    horizontalArrangement = Arrangement.spacedBy(10.dp),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    AppIcon(entry.icon, tint = Tokens.colors.accent)
                    Text(stringResource(entry.label), Modifier.weight(1f), style = Tokens.type.titleMedium)
                }
            }
        }
    }
}
