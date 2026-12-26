import SwiftUI

// MARK: - Hairline

/// A 1 px divider (the only way areas are separated: no cards).
public struct Hairline: View {
    public enum Axis { case horizontal, vertical }
    let axis: Axis
    let color: Color
    @Environment(\.displayScale) private var scale
    public init(_ axis: Axis = .horizontal, color: Color = Tokens.line) { self.axis = axis; self.color = color }
    public var body: some View {
        let _ = BodyProbe.hit(#fileID, #line)
        Rectangle().fill(color)
            .frame(width: axis == .vertical ? 1 / scale : nil, height: axis == .horizontal ? 1 / scale : nil)
    }
}

// MARK: - FlatButton

/// Flat button styles. Outline: thin tube outline, tinted on hover; active: sign-blue tint + border;
/// primary: sign-blue fill; ghost: text only; danger: red outline.
public enum FlatKind { case outline, primary, ghost, danger }

public struct FlatButtonStyle: ButtonStyle {
    var kind: FlatKind
    var active: Bool
    var compact: Bool
    @Environment(\.isEnabled) private var enabled
    @State private var hover = false

    public init(_ kind: FlatKind = .outline, active: Bool = false, compact: Bool = false) {
        self.kind = kind; self.active = active; self.compact = compact
    }

    public func makeBody(configuration: Configuration) -> some View {
        let pressed = configuration.isPressed
        configuration.label
            .font(Typo.label(compact ? 10 : 11))
            .textCase(.uppercase)
            .tracking(compact ? 1.0 : 1.6)
            .lineLimit(1)
            .padding(.horizontal, compact ? 8 : 12)
            .frame(height: compact ? 22 : 28)
            .foregroundStyle(fg)
            .background(RoundedRectangle(cornerRadius: Tokens.radius).fill(fill(pressed)))
            .overlay(RoundedRectangle(cornerRadius: Tokens.radius).strokeBorder(border, lineWidth: 1))
            .opacity(enabled ? 1 : 0.4)
            .contentShape(Rectangle())
            .onHover { hover = $0 }
            .animation(Tokens.quick, value: hover)
            .animation(Tokens.quick, value: active)
    }

    private var fg: Color {
        switch kind {
        case .primary: return .white
        case .danger: return Tokens.danger
        case .ghost: return active || hover ? Tokens.hi : Tokens.muted
        case .outline: return active || hover ? Tokens.hi : Tokens.tube
        }
    }
    private func fill(_ pressed: Bool) -> Color {
        switch kind {
        case .primary: return pressed ? Tokens.cobaltFill.opacity(0.78) : hover ? Tokens.cobaltFill.opacity(0.90) : Tokens.cobaltFill
        case .danger: return hover || pressed ? Tokens.danger.opacity(0.2) : .clear
        case .ghost: return pressed ? Tokens.tint(0.1) : hover ? Tokens.tint(0.06) : .clear
        case .outline:
            if active { return pressed ? Tokens.cobaltFill.opacity(0.32) : Tokens.cobaltWash }
            return pressed ? Tokens.tube.opacity(0.16) : hover ? Tokens.tube.opacity(0.1) : .clear
        }
    }
    private var border: Color {
        switch kind {
        case .primary, .ghost: return .clear
        case .danger: return Tokens.danger.opacity(0.6)
        case .outline: return active ? Tokens.cobaltText : Tokens.tube.opacity(hover ? 0.6 : 0.32)
        }
    }
}

/// A flat text (+ optional SF Symbol) button. `FlatButton("Play", icon: "play.fill", kind: .primary) { … }`
public struct FlatButton: View {
    let title: String
    let icon: String?
    let kind: FlatKind
    let active: Bool
    let compact: Bool
    let action: () -> Void
    public init(_ title: String, icon: String? = nil, kind: FlatKind = .outline, active: Bool = false, compact: Bool = false,
                action: @escaping () -> Void) {
        self.title = title; self.icon = icon; self.kind = kind; self.active = active; self.compact = compact; self.action = action
    }
    public var body: some View {
        let _ = BodyProbe.hit(#fileID, #line)
        Button(action: action) {
            HStack(spacing: 6) {
                if let icon { Image(systemName: icon).font(.system(size: compact ? 9 : 10.5, weight: .semibold)) }
                if !title.isEmpty { Text(title) }
            }
        }
        .buttonStyle(FlatButtonStyle(kind, active: active, compact: compact))
    }
}

/// A borderless icon button (transport, toolbar). Hover brightens; `active` tints it sign-blue.
public struct IconButton: View {
    let symbol: String
    let size: CGFloat
    let active: Bool
    let help: String?
    let action: () -> Void
    @State private var hover = false
    @Environment(\.isEnabled) private var enabled
    public init(_ symbol: String, size: CGFloat = 13, active: Bool = false, help: String? = nil, action: @escaping () -> Void) {
        self.symbol = symbol; self.size = size; self.active = active; self.help = help; self.action = action
    }
    public var body: some View {
        let _ = BodyProbe.hit(#fileID, #line)
        Button(action: action) {
            Image(systemName: symbol)
                .font(.system(size: size, weight: .medium))
                .foregroundStyle(active ? Tokens.sign : hover ? Tokens.hi : Tokens.muted)
                .frame(width: size + 16, height: size + 14)
                .background(RoundedRectangle(cornerRadius: Tokens.radius).fill(hover ? Tokens.tint(0.06) : .clear))
                .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .opacity(enabled ? 1 : 0.35)
        .onHover { hover = $0 }
        .tip(help)
    }
}

// MARK: - Segmented

/// Flat segmented control. `Segmented(selection: $mode, options: [(.both, "Both"), (.vibe, "Vibe")])`
public struct Segmented<T: Hashable>: View {
    @Binding var selection: T
    let options: [(T, String)]
    let compact: Bool
    @Namespace private var ns
    public init(selection: Binding<T>, options: [(T, String)], compact: Bool = false) {
        _selection = selection; self.options = options; self.compact = compact
    }
    public var body: some View {
        let _ = BodyProbe.hit(#fileID, #line)
        HStack(spacing: 0) {
            ForEach(Array(options.enumerated()), id: \.offset) { k, o in
                let on = o.0 == selection
                Button { withAnimation(Tokens.smooth) { selection = o.0 } } label: {
                    Text(o.1)
                        .font(Typo.label(compact ? 10 : 10.5)).textCase(.uppercase).tracking(1.2)
                        .foregroundStyle(on ? Tokens.hi : Tokens.muted)
                        .padding(.horizontal, compact ? 8 : 11)
                        .frame(height: compact ? 22 : 26)
                        .background {
                            if on {
                                Rectangle().fill(Tokens.sign.opacity(0.24))
                                    .overlay(Rectangle().strokeBorder(Tokens.sign, lineWidth: 1))
                                    .matchedGeometryEffect(id: "seg", in: ns)
                            }
                        }
                        .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                if k < options.count - 1 && options[k + 1].0 != selection && !on { Hairline(.vertical).frame(height: 12) }
            }
        }
        .overlay(RoundedRectangle(cornerRadius: Tokens.radius).strokeBorder(Tokens.line, lineWidth: 1))
        .clipShape(RoundedRectangle(cornerRadius: Tokens.radius))
    }
}

// MARK: - Chip

/// A small tag. Outline in `color`; `onRemove` adds a ×. `dashed` = a suggestion.
public struct Chip: View {
    let text: String
    let color: Color
    let dashed: Bool
    let onRemove: (() -> Void)?
    public init(_ text: String, color: Color = Tokens.cyan, dashed: Bool = false, onRemove: (() -> Void)? = nil) {
        self.text = text; self.color = color; self.dashed = dashed; self.onRemove = onRemove
    }
    public var body: some View {
        let _ = BodyProbe.hit(#fileID, #line)
        HStack(spacing: 5) {
            Circle().fill(dashed ? Tokens.faint : color).frame(width: 5, height: 5)
            Text(text).font(Typo.label(10)).textCase(.uppercase).tracking(0.8).lineLimit(1)
            if let onRemove {
                Button(action: onRemove) { Image(systemName: "xmark").font(.system(size: 7.5, weight: .bold)) }
                    .buttonStyle(.plain).foregroundStyle(Tokens.muted)
            }
        }
        .foregroundStyle(dashed ? Tokens.muted : color)
        .padding(.horizontal, 7).frame(height: 20)
        .overlay(RoundedRectangle(cornerRadius: 2)
            .strokeBorder(dashed ? Tokens.line : color.opacity(0.45), style: StrokeStyle(lineWidth: 1, dash: dashed ? [3, 2] : [])))
    }
}

// MARK: - EmptyState

/// What to show when there's nothing: says what this is and what to do next (with an optional action).
public struct EmptyState: View {
    let symbol: String
    let title: String
    let message: String
    let actionTitle: String?
    let action: (() -> Void)?
    public init(_ title: String, symbol: String = "sparkles", message: String = "", actionTitle: String? = nil, action: (() -> Void)? = nil) {
        self.title = title; self.symbol = symbol; self.message = message; self.actionTitle = actionTitle; self.action = action
    }
    public var body: some View {
        let _ = BodyProbe.hit(#fileID, #line)
        VStack(spacing: Tokens.s3) {
            Image(systemName: symbol).font(.system(size: 26, weight: .light)).foregroundStyle(Tokens.sign)
                .shadow(color: Tokens.sign.opacity(0.6), radius: 10)
            Text(title).font(Typo.label(13)).textCase(.uppercase).tracking(1.6).foregroundStyle(Tokens.tube)
            if !message.isEmpty {
                Text(message).font(Typo.body(12.5)).foregroundStyle(Tokens.muted).multilineTextAlignment(.center)
                    .frame(maxWidth: 380).fixedSize(horizontal: false, vertical: true)
            }
            if let actionTitle, let action { FlatButton(actionTitle, kind: .primary, action: action).padding(.top, Tokens.s1) }
        }
        .padding(Tokens.s8)
        .frame(maxWidth: .infinity, maxHeight: .infinity)
    }
}

// MARK: - Tooltip

public extension View {
    /// Tooltip naming the action (and its shortcut / controller button): `.tip("Play / pause", key: "Space")`.
    @ViewBuilder func tip(_ text: String?, key: String? = nil) -> some View {
        if let text { help(key.map { "\(text)  (\($0))" } ?? text) } else { self }
    }
}

// MARK: - Section header

/// A labelled section head with a hairline under it and optional trailing accessory.
public struct SectionHeader<Trailing: View>: View {
    let title: String
    let trailing: Trailing
    public init(_ title: String, @ViewBuilder trailing: () -> Trailing = { EmptyView() }) {
        self.title = title; self.trailing = trailing()
    }
    public var body: some View {
        let _ = BodyProbe.hit(#fileID, #line)
        VStack(spacing: 0) {
            HStack {
                Text(title).labelStyle(10.5, color: Tokens.sign, tracking: 2.2)
                Spacer()
                trailing
            }
            .padding(.vertical, Tokens.s2)
            Hairline()
        }
    }
}

// MARK: - Search field

/// A flat search field (no box): magnifier, text, clear button, hairline underline that lights up when focused.
public struct FlatSearchField: View {
    @Binding var text: String
    let prompt: String
    var focus: FocusState<Bool>.Binding?
    let onSubmit: () -> Void
    @FocusState private var ownFocus: Bool
    public init(_ prompt: String, text: Binding<String>, focus: FocusState<Bool>.Binding? = nil, onSubmit: @escaping () -> Void = {}) {
        _text = text; self.prompt = prompt; self.focus = focus; self.onSubmit = onSubmit
    }
    private var focused: Bool { focus?.wrappedValue ?? ownFocus }
    public var body: some View {
        let _ = BodyProbe.hit(#fileID, #line)
        HStack(spacing: 6) {
            Image(systemName: "magnifyingglass").font(.system(size: 11, weight: .semibold)).foregroundStyle(focused ? Tokens.tube : Tokens.faint)
            field
            if !text.isEmpty {
                Button { text = "" } label: { Image(systemName: "xmark.circle.fill").font(.system(size: 11)) }
                    .buttonStyle(.plain).foregroundStyle(Tokens.faint).tip("Clear")
            }
        }
        .padding(.horizontal, 8).frame(height: 28)
        .background(Tokens.tint(focused ? 0.05 : 0.03))
        .overlay(alignment: .bottom) { Rectangle().fill(focused ? Tokens.sign : Tokens.line).frame(height: 1) }
        .animation(Tokens.quick, value: focused)
    }
    @ViewBuilder private var field: some View {
        let tf = TextField("", text: $text, prompt: Text(prompt).foregroundStyle(Tokens.faint))
            .textFieldStyle(.plain).font(Typo.body(12.5)).foregroundStyle(Tokens.text).onSubmit(onSubmit)
        if let focus { tf.focused(focus) } else { tf.focused($ownFocus) }
    }
}
