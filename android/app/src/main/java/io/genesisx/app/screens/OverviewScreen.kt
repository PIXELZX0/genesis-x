package io.genesisx.app.screens

import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.outlined.ChatBubbleOutline
import androidx.compose.material.icons.outlined.Add
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import io.genesisx.app.core.Fmt
import io.genesisx.app.core.L
import io.genesisx.app.core.Overview
import io.genesisx.app.core.t
import io.genesisx.app.ui.EmptyState
import io.genesisx.app.ui.GX
import io.genesisx.app.ui.Hairline
import io.genesisx.app.ui.LargeHeader
import io.genesisx.app.ui.LocalApp
import io.genesisx.app.ui.LocalNav
import io.genesisx.app.ui.RemoteView
import io.genesisx.app.ui.Route
import io.genesisx.app.ui.SectionLabel
import io.genesisx.app.ui.StatusDot
import io.genesisx.app.ui.Tag
import io.genesisx.app.ui.mono
import io.genesisx.app.ui.rememberRemote
import io.genesisx.app.ui.sans
import kotlinx.coroutines.delay
import java.time.LocalDate
import java.time.format.TextStyle

/** Counts, the runs going now and tokens over the week (design 03-overview), refreshed every 5 seconds. */
@Composable
fun OverviewScreen() {
    val app = LocalApp.current
    val nav = LocalNav.current
    val org = app.org ?: return
    val r = rememberRemote(org.id) { app.api.get<Overview>("/api/orgs/${org.id}/overview") }
    LaunchedEffect(r) { while (true) { delay(5000); r.fetch(app::check) } }
    Column {
        LargeHeader(t("nav.overview"), t("overview.allTeams", "org" to org.name)) {
            IconButton({ nav.push(Route.NewChat) }) { Icon(Icons.Outlined.Add, t("chat.new"), tint = GX.text1) }
        }
        RemoteView(r) { d ->
            LazyColumn(Modifier.fillMaxWidth()) {
                item {
                    val cells = listOf(
                        "${d.agents}" to t("overview.agents"), "${d.vms_running}/${d.vms_total}" to t("overview.vmsRunning"),
                        "${d.runs_today}" to t("overview.runsToday"), Fmt.compact(d.tokens_today) to t("overview.tokensToday"),
                    )
                    Column(Modifier.padding(horizontal = 20.dp), verticalArrangement = Arrangement.spacedBy(10.dp)) {
                        cells.chunked(2).forEach { row ->
                            Row(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                                row.forEach { (v, label) ->
                                    Column(Modifier.weight(1f).clip(RoundedCornerShape(18.dp)).background(GX.surface).padding(horizontal = 16.dp, vertical = 16.dp)) {
                                        Text(v, style = mono(26.sp, FontWeight.Medium, GX.text2))
                                        Text(label, style = sans(14.sp, color = GX.text2))
                                    }
                                }
                            }
                        }
                    }
                }
                item { SectionLabel(t("overview.recentRuns"), Modifier.padding(start = 20.dp, top = 26.dp, bottom = 6.dp)) }
                if (d.runs.isEmpty()) item { EmptyState(t("overview.noRuns"), t("overview.noRunsBody"), Icons.Outlined.ChatBubbleOutline) }
                items(d.runs, key = { it.session_id }) { run ->
                    Row(Modifier.fillMaxWidth().clickable { nav.push(Route.Conversation(run.session_id)) }.padding(horizontal = 20.dp, vertical = 14.dp), horizontalArrangement = Arrangement.spacedBy(14.dp)) {
                        Box(Modifier.padding(top = 7.dp)) { StatusDot(null, 9.dp, GX.session(run.status)) }
                        Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(3.dp)) {
                            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                                Text(run.agent, style = sans(16.sp, FontWeight.Medium), maxLines = 1, overflow = TextOverflow.Ellipsis, modifier = Modifier.weight(1f, false))
                                if (run.kind.isNotEmpty()) Tag(L.tr("trigger", run.kind))
                            }
                            Text(run.title.ifEmpty { t("common.untitled") }, style = sans(14.sp, color = GX.text2), maxLines = 2, overflow = TextOverflow.Ellipsis)
                        }
                        Text(Fmt.ago(run.updated_at), style = mono(12.sp, color = GX.text3))
                    }
                    Hairline()
                }
                item { Week(d.usage) }
            }
        }
    }
}

/** Tokens per day, the last seven days; today is lighter. */
@Composable
private fun Week(days: List<Overview.Day>) {
    if (days.isEmpty()) return
    val max = (days.maxOf { it.tokens }).coerceAtLeast(1)
    Column(Modifier.padding(horizontal = 20.dp, vertical = 26.dp), verticalArrangement = Arrangement.spacedBy(12.dp)) {
        SectionLabel(t("overview.tokens7d"))
        Row(Modifier.fillMaxWidth().height(120.dp), horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.Bottom) {
            days.forEachIndexed { i, d ->
                val f = (d.tokens.toFloat() / max).coerceAtLeast(0.02f)
                Box(Modifier.weight(1f).fillMaxHeight(f).clip(RoundedCornerShape(6.dp)).background(if (i == days.size - 1) GX.text2 else GX.borderStrong))
            }
        }
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            days.forEach { d ->
                val label = runCatching { LocalDate.parse(d.date.take(10)).dayOfWeek.getDisplayName(TextStyle.NARROW, L.locale) }.getOrDefault("")
                Text(label, style = mono(12.sp, color = GX.text3), modifier = Modifier.weight(1f), textAlign = androidx.compose.ui.text.style.TextAlign.Center)
            }
        }
    }
}
