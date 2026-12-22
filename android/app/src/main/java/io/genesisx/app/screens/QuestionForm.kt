package io.genesisx.app.screens

import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.selection.selectableGroup
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Checkbox
import androidx.compose.material3.CheckboxDefaults
import androidx.compose.material3.RadioButton
import androidx.compose.material3.RadioButtonDefaults
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import io.genesisx.app.core.AnswerDraft
import io.genesisx.app.core.Approval
import io.genesisx.app.core.AskedQuestion
import io.genesisx.app.core.Fmt
import io.genesisx.app.core.Reply
import io.genesisx.app.core.t
import io.genesisx.app.ui.ErrorText
import io.genesisx.app.ui.Field
import io.genesisx.app.ui.GX
import io.genesisx.app.ui.PrimaryButton
import io.genesisx.app.ui.SecondaryButton
import io.genesisx.app.ui.sans

/** An agent's questions with their options, and room for an answer in one's own words. */
@Composable
fun QuestionForm(a: Approval, busy: Boolean, error: String?, onReply: (Reply) -> Unit) {
    val asked = remember(a.id) { a.questions }
    var drafts by remember(a.id) { mutableStateOf(asked.map { AnswerDraft() }) }
    Column(verticalArrangement = Arrangement.spacedBy(20.dp)) {
        asked.forEachIndexed { i, q ->
            Choices(q, drafts[i]) { d -> drafts = drafts.toMutableList().also { it[i] = d } }
        }
        Text(t("human.question.until", "when" to Fmt.until(a.expires_at)), style = sans(12.5.sp, color = GX.text3))
        error?.let { ErrorText(it) }
        Row(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
            SecondaryButton(t("human.question.skip"), Modifier.weight(1f), enabled = !busy) { onReply(Reply.Deny) }
            PrimaryButton(t("human.question.send"), Modifier.weight(1f), enabled = drafts.all { it.given }, busy = busy) { onReply(Reply.Answers(drafts)) }
        }
    }
}

@Composable
private fun Choices(q: AskedQuestion, d: AnswerDraft, set: (AnswerDraft) -> Unit) {
    val many = q.multiple == true
    Column(if (many) Modifier else Modifier.selectableGroup(), verticalArrangement = Arrangement.spacedBy(8.dp)) {
        Text(q.question, style = sans(15.sp, FontWeight.Medium).copy(lineHeight = 21.sp))
        if (many) Text(t("human.question.many"), style = sans(12.5.sp, color = GX.text3))
        q.options.forEach { o -> Choice(o.label, o.description, o.label in d.selected, many) { set(d.pick(o.label, many)) } }
        Choice(t("human.question.other"), null, d.other, many) { set(d.pickOther(many)) }
        if (d.other) Field(null, d.text, { set(d.copy(text = it)) }, placeholder = t("human.question.otherHint"), singleLine = false)
    }
}

@Composable
private fun Choice(title: String, sub: String?, checked: Boolean, many: Boolean, onPick: () -> Unit) {
    val shape = RoundedCornerShape(12.dp)
    val box = Modifier.fillMaxWidth().clip(shape).border(1.dp, if (checked) GX.ink else GX.borderStrong, shape)
    Row(
        (if (many) box.toggleable(checked, role = Role.Checkbox) { onPick() } else box.selectable(checked, role = Role.RadioButton, onClick = onPick))
            .heightIn(min = 48.dp).padding(horizontal = 14.dp, vertical = 10.dp),
        verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(12.dp),
    ) {
        // The row is the control; the box or dot only shows its state.
        if (many) Checkbox(checked, null, colors = CheckboxDefaults.colors(checkedColor = GX.ink, checkmarkColor = GX.onInk, uncheckedColor = GX.field))
        else RadioButton(checked, null, colors = RadioButtonDefaults.colors(selectedColor = GX.ink, unselectedColor = GX.field))
        Column(Modifier.weight(1f)) {
            Text(title, style = sans(15.sp))
            if (!sub.isNullOrBlank()) Text(sub, style = sans(13.sp, color = GX.text2).copy(lineHeight = 18.sp))
        }
    }
}
