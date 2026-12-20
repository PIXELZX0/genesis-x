package io.genesisx.app.ui

import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.staticCompositionLocalOf

/** The screens a tab can push. */
sealed interface Route {
    data class Conversation(val session: String) : Route
    data class Room(val room: String) : Route
    data class Artifact(val id: String, val version: Int?) : Route
    data class Agent(val id: String) : Route
    data object NewChat : Route
    data object Account : Route
    data object Vault : Route
    data class VaultItem(val id: String) : Route
    data object Access : Route
    data object Widgets : Route
    data class Widget(val id: String) : Route
}

enum class Tab { Overview, Chat, Agents, Approvals, More }

/** A stack of screens over the tabs; the tab bar shows only when it is empty. */
class Navigator {
    val stack = mutableStateListOf<Route>()
    fun push(r: Route) { if (stack.lastOrNull() != r) stack.add(r) }
    fun pop() { if (stack.isNotEmpty()) stack.removeAt(stack.size - 1) }
    fun replace(r: Route) { pop(); push(r) }
    fun reset() = stack.clear()
}

val LocalNav = staticCompositionLocalOf<Navigator> { error("no navigator") }
