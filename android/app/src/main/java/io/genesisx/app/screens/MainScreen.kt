package io.genesisx.app.screens

import androidx.activity.compose.BackHandler
import androidx.compose.animation.AnimatedContent
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.slideInHorizontally
import androidx.compose.animation.slideOutHorizontally
import androidx.compose.animation.togetherWith
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.consumeWindowInsets
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.padding
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.outlined.ChatBubbleOutline
import androidx.compose.material.icons.outlined.GridView
import androidx.compose.material.icons.outlined.MoreHoriz
import androidx.compose.material.icons.outlined.SmartToy
import androidx.compose.material.icons.outlined.VerifiedUser
import androidx.compose.material3.Badge
import androidx.compose.material3.BadgedBox
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.NavigationBar
import androidx.compose.material3.NavigationBarItem
import androidx.compose.material3.NavigationBarItemDefaults
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.unit.sp
import io.genesisx.app.core.t
import io.genesisx.app.ui.GX
import io.genesisx.app.ui.LocalApp
import io.genesisx.app.ui.LocalNav
import io.genesisx.app.ui.Navigator
import io.genesisx.app.ui.Route
import io.genesisx.app.ui.Tab
import io.genesisx.app.ui.sans
import io.genesisx.app.ui.toast

/** The signed-in app: five tabs, and the screens pushed over them. */
@Composable
fun MainScreen() {
    val app = LocalApp.current
    val ctx = LocalContext.current
    val nav = remember { Navigator() }
    var tab by rememberSaveable { mutableStateOf(Tab.Overview) }

    // Links from widgets and notifications.
    LaunchedEffect(app.pendingLink) {
        val u = app.pendingLink ?: return@LaunchedEffect
        app.pendingLink = null
        val parts = u.pathSegments
        when (u.host) {
            "approvals" -> { nav.reset(); tab = Tab.Approvals }
            "chat" -> parts.firstOrNull()?.let { nav.push(Route.Conversation(it)) }
            "agents" -> if (parts.size == 2 && parts[1] == "chat") {
                runCatching { app.openChat(parts[0]) }.onSuccess { nav.push(Route.Conversation(it)) }.onFailure { ctx.toast(it.message ?: "") }
            } else { nav.reset(); tab = Tab.Agents }
            "widgets" -> parts.firstOrNull()?.let { nav.push(Route.Widget(it)) } ?: nav.push(Route.Widgets)
        }
    }
    BackHandler(nav.stack.isNotEmpty()) { nav.pop() }
    BackHandler(nav.stack.isEmpty() && tab != Tab.Overview) { tab = Tab.Overview }

    CompositionLocalProvider(LocalNav provides nav) {
        // Deeper slides in from the side; back slides out.
        AnimatedContent(nav.stack.size to nav.stack.lastOrNull(), transitionSpec = {
            if (targetState.first > initialState.first) (slideInHorizontally { it / 3 } + fadeIn()) togetherWith fadeOut()
            else fadeIn() togetherWith (slideOutHorizontally { it / 3 } + fadeOut())
        }, label = "nav") { (_, route) ->
            if (route == null) Tabs(tab) { tab = it } else Pushed(route)
        }
    }
}

@Composable
private fun Tabs(tab: Tab, select: (Tab) -> Unit) {
    val app = LocalApp.current
    // Five labels share the width: they grow with the text size only as far as they fit.
    val small = (12f / (LocalDensity.current.fontScale / 1.25f).coerceAtLeast(1f)).sp
    Scaffold(
        containerColor = GX.bg,
        bottomBar = {
            Column {
                HorizontalDivider(color = GX.border)
                NavigationBar(containerColor = GX.bg, tonalElevation = androidx.compose.ui.unit.Dp(0f)) {
                    listOf(
                        Triple(Tab.Overview, Icons.Outlined.GridView, t("nav.overview")) to 0,
                        Triple(Tab.Chat, Icons.Outlined.ChatBubbleOutline, t("nav.chat")) to app.unreadRooms,
                        Triple(Tab.Agents, Icons.Outlined.SmartToy, t("nav.agents")) to 0,
                        Triple(Tab.Approvals, Icons.Outlined.VerifiedUser, t("nav.approvals")) to app.pendingApprovals,
                        Triple(Tab.More, Icons.Outlined.MoreHoriz, t("ios.more")) to 0,
                    ).forEach { (spec, badge) ->
                        val (tb, icon, label) = spec
                        NavigationBarItem(
                            selected = tab == tb, onClick = { select(tb) },
                            icon = {
                                val waits = tb == Tab.Approvals
                                BadgedBox(badge = {
                                    if (badge > 0) Badge(
                                        Modifier.clearAndSetSemantics { contentDescription = t(if (waits) "nav.waiting" else "nav.unread", "n" to badge) },
                                        containerColor = if (waits) GX.warn else GX.ink, contentColor = GX.onInk,
                                    ) { Text(if (badge > 99) "99+" else "$badge", style = sans(small, color = GX.onInk)) }
                                }) {
                                    Icon(icon, null)
                                }
                            },
                            label = { Text(label, style = sans(small, color = Color.Unspecified), maxLines = 1) },
                            colors = NavigationBarItemDefaults.colors(
                                selectedIconColor = GX.text1, selectedTextColor = GX.text1, indicatorColor = GX.raised,
                                unselectedIconColor = GX.text2, unselectedTextColor = GX.text2,
                            ),
                        )
                    }
                }
            }
        },
    ) { pad ->
        Box(Modifier.fillMaxSize().padding(pad).consumeWindowInsets(pad).imePadding()) {
            when (tab) {
                Tab.Overview -> OverviewScreen { select(Tab.Approvals) }
                Tab.Chat -> ChatsScreen()
                Tab.Agents -> AgentsScreen()
                Tab.Approvals -> ApprovalsScreen()
                Tab.More -> MoreScreen()
            }
        }
    }
}

@Composable
private fun Pushed(r: Route) {
    when (r) {
        is Route.Conversation -> ConversationScreen(r.session)
        is Route.Room -> RoomScreen(r.room)
        is Route.Artifact -> ArtifactScreen(r.id, r.version)
        is Route.Agent -> AgentScreen(r.id)
        Route.NewChat -> NewChatScreen()
        Route.Account -> AccountScreen()
        Route.Vault -> VaultScreen()
        is Route.VaultItem -> VaultItemScreen(r.id)
        Route.Access -> AccessScreen()
        Route.Widgets -> WidgetsScreen()
        is Route.Widget -> WidgetScreen(r.id)
    }
}
