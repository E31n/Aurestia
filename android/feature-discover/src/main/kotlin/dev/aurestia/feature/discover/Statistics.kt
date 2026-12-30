package dev.aurestia.feature.discover

import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.selection.selectableGroup
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Text
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.*
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import dev.aurestia.bridge.*
import dev.aurestia.design.*
import java.time.LocalDate
import java.time.YearMonth
import java.time.format.DateTimeFormatter
import java.time.format.TextStyle
import java.time.temporal.ChronoUnit
import java.util.Locale

@Composable
internal fun StatsRanges(range: StatsRange, select: (StatsRange) -> Unit) {
    val colors = Tokens.colors
    Row(Modifier.padding(horizontal = 20.dp).background(colors.surfaceRaised, CircleShape)
        .padding(4.dp).selectableGroup(), verticalAlignment = Alignment.CenterVertically) {
        for (option in StatsRange.entries) {
            val checked = range == option
            val name = when (option) {
                StatsRange.Week -> R.string.disc_week
                StatsRange.Month -> R.string.disc_month
                StatsRange.Year -> R.string.disc_year
                StatsRange.All -> R.string.disc_all
            }
            Text(stringResource(name), Modifier.weight(1f).clip(CircleShape)
                .then(if (checked) Modifier.background(colors.accent) else Modifier)
                .selectable(checked, role = Role.Tab) { select(option) }.padding(vertical = 11.dp),
                color = if (checked) colors.accentInk else colors.ink, textAlign = TextAlign.Center,
                style = Tokens.type.labelLarge)
        }
    }
}

internal data class ListeningBar(val label: String, val detail: String, val ms: Long)
internal data class CalendarBars(val start: LocalDate, val end: LocalDate, val title: Int, val bars: List<ListeningBar>)

// The report omits days without a play and uses local YYYYMMDD keys.
internal fun calendarBars(days: List<DayTotal>, range: StatsRange, today: LocalDate, locale: Locale): CalendarBars {
    val totals = days.associate { day ->
        LocalDate.of(day.day / 10000, day.day / 100 % 100, day.day % 100) to day.listenedMs
    }
    val start = when (range) {
        StatsRange.Week -> today.minusDays(6)
        StatsRange.Month -> today.minusDays(29)
        StatsRange.Year -> today.minusDays(364)
        StatsRange.All -> totals.keys.minOrNull()?.coerceAtMost(today) ?: today
    }
    val count = ChronoUnit.DAYS.between(start, today).toInt() + 1
    if (count <= 31) {
        val date = DateTimeFormatter.ofPattern("MMM d", locale)
        return CalendarBars(start, today, R.string.disc_days, List(count) {
            val day = start.plusDays(it.toLong())
            val label = if (count <= 7) day.dayOfWeek.getDisplayName(TextStyle.NARROW, locale)
                else day.dayOfMonth.toString()
            ListeningBar(label, day.format(date), totals[day] ?: 0L)
        })
    }
    if (count <= 366) {
        val monthly = totals.entries.groupBy { YearMonth.from(it.key) }
        val first = YearMonth.from(start)
        val months = ChronoUnit.MONTHS.between(first, YearMonth.from(today)).toInt() + 1
        val date = DateTimeFormatter.ofPattern("MMM yyyy", locale)
        return CalendarBars(start, today, R.string.disc_months, List(months) {
            val month = first.plusMonths(it.toLong())
            ListeningBar(month.month.getDisplayName(TextStyle.NARROW, locale), month.format(date),
                monthly[month].orEmpty().sumOf { it.value })
        })
    }
    val years = totals.entries.groupBy { it.key.year }
    return CalendarBars(start, today, R.string.disc_years, (start.year..today.year).map { year ->
        ListeningBar(year.toString(), year.toString(), years[year].orEmpty().sumOf { it.value })
    })
}

@Composable
private fun duration(ms: Long) = if (ms in 1L..59_999L) stringResource(R.string.disc_under_minute)
    else stringResource(R.string.disc_duration, ms / 3600000, ms / 60000 % 60)

@Composable
internal fun Statistics(core: CoreClient, stats: StatsReport, range: StatsRange, open: (Route) -> Unit) {
    val locale = Locale.getDefault()
    val chart = remember(stats, range, locale) { calendarBars(stats.byDay, range, LocalDate.now(), locale) }
    val counts = stats.totals()
    val colors = Tokens.colors
    LazyColumn(contentPadding = PaddingValues(20.dp)) {
        item {
            val date = DateTimeFormatter.ofPattern(if (chart.start.year == chart.end.year) "MMM d" else "MMM d, yyyy", locale)
            Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                Text(stringResource(R.string.disc_period, chart.start.format(date), chart.end.format(date)),
                    Modifier.weight(1f), style = Tokens.type.bodySmall, color = colors.inkMuted)
                Text(stringResource(R.string.disc_plays, stats.plays), style = Tokens.type.bodySmall, color = colors.inkMuted)
            }
            Text(duration(stats.listenedMs), style = Tokens.type.displayMedium, fontWeight = FontWeight.Bold,
                letterSpacing = (-1).sp)
            if (stats.byDay.isNotEmpty()) BarChart(chart.title, chart.bars)
        }
        val groups = listOf(Triple(R.string.disc_artists, RouteKind.Artist, stats.topArtists),
            Triple(R.string.disc_tracks, RouteKind.Tracks, stats.topTracks),
            Triple(R.string.disc_albums, RouteKind.Album, stats.topAlbums))
        for ((label, kind, ranked) in groups) {
            if (ranked.isNotEmpty()) item {
                HorizontalDivider(Modifier.padding(vertical = 14.dp), color = colors.border)
                Text(stringResource(label), Modifier.semantics { heading() }, style = Tokens.type.titleLarge)
            }
            itemsIndexed(ranked) { rank, entry ->
                Row(Modifier.fillMaxWidth().heightIn(min = 60.dp).clickable(role = Role.Button) {
                    if (kind == RouteKind.Tracks) core.play(PlayTarget.Tracks(listOf(entry.id))) else open(kind.route(entry.id))
                }, verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                    Text(stringResource(R.string.disc_rank, rank + 1), style = Tokens.type.bodySmall, color = colors.inkMuted)
                    Cover(core, entry.cover, Modifier.size(44.dp).clip(if (kind == RouteKind.Artist) CircleShape else Tokens.shapes.small))
                    Text(entry.name, Modifier.weight(1f), maxLines = 2, overflow = TextOverflow.Ellipsis, style = Tokens.type.titleSmall)
                    Text(stringResource(R.string.disc_plays, entry.plays), color = colors.inkMuted, style = Tokens.type.bodySmall)
                }
            }
        }
        item {
            HorizontalDivider(Modifier.padding(vertical = 14.dp), color = colors.border)
            if (stats.byHour.isNotEmpty()) {
                Text(stringResource(R.string.disc_hours), style = Tokens.type.titleLarge)
                BarChart(R.string.disc_hours, stats.byHour.mapIndexed { hour, value ->
                    ListeningBar(hour.toString(), stringResource(R.string.disc_hour, hour), value)
                })
            }
            val streak = stringResource(R.string.disc_streak, counts.streak, counts.discovered)
            Text(streak, Modifier.padding(top = 16.dp), color = colors.inkMuted)
            ShareTotals(stringResource(R.string.disc_summary, counts.plays, duration(counts.listenedMs)), streak)
        }
    }
}

@Composable
private fun BarChart(label: Int, bars: List<ListeningBar>) {
    val title = stringResource(label)
    val colors = Tokens.colors
    val peak = bars.maxOf { it.ms }.coerceAtLeast(1L)
    var selected by remember(bars) { mutableIntStateOf(bars.indexOfFirst { it.ms == peak }.coerceAtLeast(0)) }
    val active = bars[selected]
    Text(stringResource(R.string.disc_bar, active.detail, duration(active.ms)), Modifier.padding(vertical = 6.dp),
        style = Tokens.type.labelSmall, color = colors.accent)
    BoxWithConstraints(Modifier.fillMaxWidth().semantics { contentDescription = title }) {
        val chartWidth = maxWidth
        val slot = chartWidth / bars.size
        val minLabel = if (bars.any { it.label.length > 2 }) 42.dp else 24.dp
        val step = kotlin.math.ceil(minLabel / slot).toInt().coerceIn(1, bars.size)
        Column {
            Row(Modifier.height(112.dp).selectableGroup(), verticalAlignment = Alignment.Bottom) {
                bars.forEachIndexed { i, bar ->
                    val checked = i == selected
                    val color = if (checked) colors.accent else colors.inkMuted
                    val description = stringResource(R.string.disc_bar, bar.detail, duration(bar.ms))
                    Box(Modifier.weight(1f).fillMaxHeight().selectable(checked, role = Role.Button) { selected = i }
                        .semantics { contentDescription = description }, contentAlignment = Alignment.BottomCenter) {
                        Box(Modifier.fillMaxWidth(.72f).fillMaxHeight(bar.ms.toFloat() / peak)
                            .background(Brush.verticalGradient(listOf(color.copy(alpha = if (checked) 1f else .55f),
                                color.copy(alpha = if (checked) .55f else .16f))), RoundedCornerShape(6.dp)))
                    }
                }
            }
            Box(Modifier.fillMaxWidth().padding(top = 6.dp)) {
                bars.forEachIndexed { i, bar ->
                    if (i % step == 0) {
                        val width = slot * step
                        Text(bar.label, Modifier.offset(x = (slot * (i + .5f) - width / 2).coerceIn(0.dp, (chartWidth - width).coerceAtLeast(0.dp)))
                            .width(width), textAlign = TextAlign.Center, maxLines = 1, style = Tokens.type.labelSmall,
                            color = if (i == selected) colors.accent else colors.inkMuted)
                    }
                }
            }
        }
    }
}
