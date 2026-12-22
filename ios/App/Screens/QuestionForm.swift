import GXKit
import SwiftUI

/// An agent's questions with their options, and room for an answer in one's own words.
struct QuestionForm: View {
    let a: Approval
    let reply: (ApprovalReply) async throws -> Void
    @Environment(\.dynamicTypeSize) private var type
    @State private var drafts: [AnswerDraft]
    @State private var answered = 0

    init(a: Approval, reply: @escaping (ApprovalReply) async throws -> Void) {
        self.a = a
        self.reply = reply
        _drafts = State(initialValue: a.questions.map { _ in AnswerDraft() })
    }

    var body: some View {
        let asked = a.questions
        let buttons = type.isAccessibilitySize ? AnyLayout(VStackLayout(spacing: 10)) : AnyLayout(HStackLayout(spacing: 10))
        VStack(alignment: .leading, spacing: 20) {
            ForEach(asked.indices, id: \.self) { i in
                Choices(q: asked[i], draft: $drafts[i])
            }
            buttons {
                ActionButton(action: { try await reply(.deny) }) { Text(t("human.question.skip")) }
                    .buttonStyle(SecondaryButtonStyle(full: true))
                    .accessibilityIdentifier("skip")
                ActionButton(action: {
                    try await reply(.answers(drafts))
                    answered += 1
                }) { Text(t("human.question.send")) }
                    .buttonStyle(PrimaryButtonStyle(full: true))
                    .disabled(!drafts.allSatisfy(\.given))
                    .accessibilityIdentifier("answer")
            }
        }
        .sensoryFeedback(.success, trigger: answered)
    }
}

private struct Choices: View {
    let q: AskedQuestion
    @Binding var draft: AnswerDraft
    @FocusState private var writing: Bool

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            Text(q.question).font(.gx(15, .medium)).lineSpacing(3).foregroundStyle(GX.text1)
                .fixedSize(horizontal: false, vertical: true)
                .accessibilityAddTraits(.isHeader)
            if q.multiple { Text(t("human.question.many")).font(.gx(12.5)).foregroundStyle(GX.text3) }
            ForEach(q.options, id: \.label) { o in
                choice(o.label, o.description, draft.selected.contains(o.label)) { draft.pick(o.label, multiple: q.multiple) }
            }
            choice(t("human.question.other"), nil, draft.other) {
                draft.pickOther(multiple: q.multiple)
                writing = draft.other
            }
            if draft.other {
                TextField(t("human.question.otherHint"), text: $draft.text, axis: .vertical)
                    .lineLimit(1...5)
                    .focused($writing)
                    .font(.gx(15)).foregroundStyle(GX.text1).tint(GX.text1)
                    .padding(.horizontal, 14).padding(.vertical, 12)
                    .background(RoundedRectangle(cornerRadius: GX.radius).fill(GX.bg))
                    .overlay(RoundedRectangle(cornerRadius: GX.radius).stroke(GX.field, lineWidth: 1))
                    .accessibilityLabel(t("human.question.other"))
            }
        }
    }

    func choice(_ title: String, _ sub: String?, _ on: Bool, pick: @escaping () -> Void) -> some View {
        Button(action: pick) {
            HStack(alignment: .center, spacing: 12) {
                Image(systemName: q.multiple ? (on ? "checkmark.square.fill" : "square") : (on ? "largecircle.fill.circle" : "circle"))
                    .font(.system(size: 18)).foregroundStyle(on ? GX.ink : GX.field)
                    .accessibilityHidden(true)
                VStack(alignment: .leading, spacing: 2) {
                    Text(title).font(.gx(15)).foregroundStyle(GX.text1)
                    if let sub, !sub.isEmpty { Text(sub).font(.gx(13)).foregroundStyle(GX.text2) }
                }
                .multilineTextAlignment(.leading)
                .fixedSize(horizontal: false, vertical: true)
                Spacer(minLength: 0)
            }
            .padding(.horizontal, 14).padding(.vertical, 10)
            .frame(maxWidth: .infinity, minHeight: 48, alignment: .leading)
            .overlay(RoundedRectangle(cornerRadius: 12).stroke(on ? GX.ink : GX.borderStrong, lineWidth: 1))
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .accessibilityElement(children: .combine)
        .accessibilityAddTraits(on ? .isSelected : [])
    }
}
