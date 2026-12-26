import SwiftUI

// Комментарии к постам ленты (как `ArticleComposer` на desktop).

extension Notification.Name {
    /// Отправлен комментарий к статье; `object` — её id (`Int64`).
    static let anilotArticleCommented = Notification.Name("anilot.articleCommented")
}

/// Форма комментария к посту — одна на экран и привязана к одной статье.
/// Состояние живёт выше ленивого списка, поэтому черновик не теряется при прокрутке.
@MainActor
final class ArticleComposer: ObservableObject {
    /// Статья, к которой относится черновик.
    @Published private(set) var target: Int64 = 0
    @Published var text = ""
    @Published private(set) var expanded = false
    @Published private(set) var sending = false
    @Published var alert: String?
    /// Поставить курсор в поле после раскрытия формы (один раз, а не при каждой прокрутке).
    var wantsFocus = false

    /// Статья, под карточкой которой раскрыта форма.
    var openId: Int64? { expanded ? target : nil }

    /// Черновик другой статьи сбрасывается.
    func aim(_ id: Int64) {
        guard target != id else { return }
        target = id
        text = ""
        expanded = false
    }

    func toggle(_ id: Int64) {
        aim(id)
        expanded.toggle()
        wantsFocus = expanded
    }

    func send() {
        let id = target
        let message = text.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !message.isEmpty, id > 0, !sending else { return }
        sending = true
        Task {
            do {
                try await Api.addArticleComment(id, message)
                if target == id {
                    text = ""
                    expanded = false
                }
                NotificationCenter.default.post(name: .anilotArticleCommented, object: id)
                alert = "Комментарий отправлен"
            } catch {
                alert = "Не удалось отправить комментарий: \(humanMessage(error))"
            }
            sending = false
        }
    }
}

/// Поле ввода с кнопкой отправки; без входа в аккаунт — приглашение войти.
struct ArticleCommentForm: View {
    @EnvironmentObject var app: AppState
    @Environment(\.pal) private var pal
    @ObservedObject var composer: ArticleComposer
    let articleId: Int64
    var autoFocus = true
    @FocusState private var focused: Bool

    var body: some View {
        if !app.authorized {
            HStack(spacing: 12) {
                Text("Войдите в аккаунт, чтобы писать комментарии").font(.footnote).foregroundStyle(pal.muted)
                Spacer()
                NavigationLink("Войти", value: Route.login).buttonStyle(AniButtonStyle())
            }
        } else {
            let own = composer.target == articleId
            let empty = !own || composer.text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
            HStack(alignment: .bottom, spacing: 8) {
                TextField("Ваш комментарий", text: Binding(
                    get: { composer.target == articleId ? composer.text : "" },
                    set: { composer.aim(articleId); composer.text = $0 }
                ), axis: .vertical)
                    .lineLimit(1...5)
                    .focused($focused)
                    .padding(.horizontal, 12).padding(.vertical, 10)
                    .background(pal.surface2, in: RoundedRectangle(cornerRadius: 10))

                Button { composer.send() } label: {
                    Group {
                        if own && composer.sending { ProgressView() }
                        else { Image(systemName: "paperplane.fill") }
                    }
                    .frame(width: 44, height: 44)
                }
                .buttonStyle(.plain)
                .foregroundStyle(empty ? pal.muted : pal.accent)
                .disabled(empty || composer.sending)
                .accessibilityLabel("Отправить")
            }
            .onAppear {
                if autoFocus && composer.wantsFocus {
                    composer.wantsFocus = false
                    focused = true
                }
            }
        }
    }
}

extension View {
    func onArticleCommented(_ action: @escaping (Int64) -> Void) -> some View {
        onReceive(NotificationCenter.default.publisher(for: .anilotArticleCommented)) { note in
            if let id = note.object as? Int64 { action(id) }
        }
    }

    /// Результат отправки комментария (успех или ошибка).
    func articleComposerAlert(_ composer: ArticleComposer) -> some View {
        modifier(ArticleComposerAlert(composer: composer))
    }
}

private struct ArticleComposerAlert: ViewModifier {
    @ObservedObject var composer: ArticleComposer

    func body(content: Content) -> some View {
        content.alert(composer.alert ?? "", isPresented: Binding(get: { composer.alert != nil }, set: { if !$0 { composer.alert = nil } })) {
            Button("OK", role: .cancel) {}
        }
    }
}

extension Paged where T == Article {
    /// Увеличивает счётчик 💬 у загруженной статьи.
    func countComment(_ articleId: Int64) {
        for i in items.indices where items[i].id == articleId { items[i].commentCount += 1 }
    }
}
