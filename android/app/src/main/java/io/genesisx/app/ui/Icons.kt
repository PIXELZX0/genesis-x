package io.genesisx.app.ui

import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.outlined.AutoStories
import androidx.compose.material.icons.outlined.Build
import androidx.compose.material.icons.outlined.Category
import androidx.compose.material.icons.outlined.Description
import androidx.compose.material.icons.outlined.Dns
import androidx.compose.material.icons.outlined.Email
import androidx.compose.material.icons.outlined.History
import androidx.compose.material.icons.outlined.Inbox
import androidx.compose.material.icons.outlined.Language
import androidx.compose.material.icons.outlined.Monitor
import androidx.compose.material.icons.outlined.Power
import androidx.compose.material.icons.outlined.Psychology
import androidx.compose.material.icons.outlined.Terminal
import androidx.compose.ui.graphics.vector.ImageVector

/** The icon of a tool, as the panel and the iOS app pick them. */
fun toolIcon(name: String): ImageVector = when (name) {
    "bash" -> Icons.Outlined.Terminal
    "read_file", "write_file", "edit_file", "glob", "grep" -> Icons.Outlined.Description
    "browser" -> Icons.Outlined.Language
    "computer" -> Icons.Outlined.Monitor
    "memory", "long_term_memory" -> Icons.Outlined.Psychology
    "session_history" -> Icons.Outlined.History
    "send_email" -> Icons.Outlined.Email
    "read_email" -> Icons.Outlined.Inbox
    "skill" -> Icons.Outlined.AutoStories
    "artifact" -> Icons.Outlined.Category
    else -> when {
        name == "mcp" || name.startsWith("mcp__") -> Icons.Outlined.Power
        name.contains("computer") || name.contains("vm") -> Icons.Outlined.Dns
        else -> Icons.Outlined.Build
    }
}
