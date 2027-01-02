import Foundation
import Observation
import UserNotifications
#if os(iOS)
import BackgroundTasks
import UIKit
#elseif os(macOS)
import AppKit
#endif

/// Notifications for new messages.
///
/// The app always writes notifications itself, from what it decrypted: after
/// each sync it posts one for every new message that isn't on screen. A push
/// only wakes the app; it comes from Apple's push service when the server has
/// an APNs key and this build is signed for push, which takes a paid Apple
/// developer account. Without push, the Mac shows notifications while
/// Messenger runs (also with its window closed), and the iPhone while
/// Messenger is open, sharing location, or checking in the background.
@MainActor
@Observable
final class MessageNotifications: NSObject {
    /// Whether pushes can wake this device.
    enum Push: Equatable {
        /// Not looked at yet, or notifications are off.
        case unknown
        /// The server has no APNs key, so it can't wake Apple devices.
        case serverCantPush
        /// This build isn't signed for push (a free Apple developer account).
        case notSigned
        case registering
        case on
        case failed(String)
    }

    static let shared = MessageNotifications()

    private(set) var enabled: Bool
    /// Names and message text in notifications, or just "New message".
    private(set) var previews: Bool
    private(set) var authorization: UNAuthorizationStatus = .notDetermined
    private(set) var push: Push = .unknown

    /// A notification was tapped: the chat, and the thread if it's a reply in
    /// one, or what a reminder is about.
    @ObservationIgnored var onOpen: ((Place) -> Void)?
    /// A push arrived while the app runs: time to sync.
    @ObservationIgnored var onPush: (() -> Void)?
    /// A call's notification was used: its id, and whether to answer it.
    @ObservationIgnored var onCall: ((String, Bool) -> Void)?
    /// "Done" on a reminder, with its message. Waited for: the app may be
    /// asleep again right after.
    @ObservationIgnored var onReminderDone: (@MainActor (String) async -> Void)?
    /// To be reminded again: its chat, its message, and when.
    @ObservationIgnored var onRemindAgain: (@MainActor (String, String, Date) async -> Void)?
    /// The reminders the system had are gone: it needs them again.
    @ObservationIgnored var onRemindersDropped: (() -> Void)?
    /// Apple handed out a device token, for the server.
    @ObservationIgnored var onToken: ((Data) -> Void)?

    @ObservationIgnored private let center = UNUserNotificationCenter.current()
    private static let enabledKey = "notifications.enabled"
    private static let previewsKey = "notifications.previews"

    private override init() {
        let defaults = UserDefaults.standard
        enabled = defaults.object(forKey: Self.enabledKey) as? Bool ?? true
        previews = defaults.object(forKey: Self.previewsKey) as? Bool ?? true
        super.init()
        // Before launch finishes, so tapping a notification that launched the app is seen.
        center.delegate = self
        func category(_ identifier: String, answer: String, decline: String) -> UNNotificationCategory {
            UNNotificationCategory(
                identifier: identifier,
                actions: [
                    UNNotificationAction(identifier: Self.answerAction, title: answer, options: [.foreground]),
                    UNNotificationAction(identifier: Self.declineAction, title: decline, options: [.destructive]),
                ],
                intentIdentifiers: []
            )
        }
        center.setNotificationCategories([
            category(Self.callCategory, answer: "Answer", decline: "Decline"),
            category(Self.groupCallCategory, answer: "Join", decline: "Not now"),
            UNNotificationCategory(
                identifier: Self.reminderCategory,
                actions: [
                    UNNotificationAction(identifier: Self.doneAction, title: "Done", icon: .init(systemImageName: "checkmark")),
                ] + RemindAgain.allCases.map {
                    UNNotificationAction(identifier: $0.rawValue, title: $0.title, icon: .init(systemImageName: $0.symbol))
                },
                intentIdentifiers: []
            ),
        ])
    }

    private static let callCategory = "call"
    private static let groupCallCategory = "group-call"
    nonisolated private static let answerAction = "answer"
    nonisolated private static let declineAction = "decline"
    nonisolated private static let doneAction = "done"
    private static let reminderCategory = "reminder"

    // MARK: - Settings

    func setEnabled(_ on: Bool) {
        enabled = on
        UserDefaults.standard.set(on, forKey: Self.enabledKey)
        if !on {
            push = .unknown
            clearAll()
            center.removeAllPendingNotificationRequests()
        }
    }

    func setPreviews(_ on: Bool) {
        previews = on
        UserDefaults.standard.set(on, forKey: Self.previewsKey)
        // Those that wait with the system say what they said before.
        Task {
            await dropWaitingReminders()
            onRemindersDropped?()
        }
    }

    /// The account left this device: nothing on screen or to come, settings back to the start.
    func forget() {
        push = .unknown
        clearAll()
        center.removeAllPendingNotificationRequests()
        UserDefaults.standard.removeObject(forKey: Self.enabledKey)
        UserDefaults.standard.removeObject(forKey: Self.previewsKey)
        enabled = true
        previews = true
    }

    // MARK: - Permission and push

    /// Notifications are switched on here, and the system lets us show them.
    var canShow: Bool { enabled && (authorization == .authorized || authorization == .provisional) }

    func refreshAuthorization() async {
        authorization = await center.notificationSettings().authorizationStatus
    }

    /// Asks once whether the app may show notifications.
    func requestAuthorizationIfNeeded() async {
        await refreshAuthorization()
        guard enabled, authorization == .notDetermined else { return }
        _ = try? await center.requestAuthorization(options: [.alert, .sound, .badge])
        await refreshAuthorization()
    }

    /// Registers with Apple's push service, when the server can push (it has
    /// an APNs key). Apple answers through the app delegate.
    func registerForPushes(serverCanPush: Bool) {
        guard enabled else {
            push = .unknown
            return
        }
        guard serverCanPush else {
            push = .serverCantPush
            return
        }
        if push != .on { push = .registering }
        #if os(iOS)
        UIApplication.shared.registerForRemoteNotifications()
        #elseif os(macOS)
        NSApplication.shared.registerForRemoteNotifications()
        #endif
    }

    func didRegister(token: Data) {
        guard enabled else { return }
        onToken?(token)
    }

    func didFailToRegister(_ error: Error) {
        let text = error.localizedDescription
        // Builds without the push entitlement (a free account) end up here.
        push = text.contains("aps-environment") ? .notSigned : .failed(text)
    }

    /// The server took the token, or didn't.
    func tokenSent(_ error: String?) {
        push = error.map { .failed($0) } ?? .on
    }

    // MARK: - Showing and clearing

    /// Posts one notification per message, grouped by chat, leaving out the
    /// chats in `skipping` (on screen already).
    func show(_ notes: [MessageNotification], skipping: (MessageNotification) -> Bool) {
        guard enabled else { return }
        let shown = notes.filter { !skipping($0) }
        guard !shown.isEmpty else { return }
        removeDeliveredPushAlerts()
        for note in shown {
            let content = UNMutableNotificationContent()
            if previews {
                content.title = note.title
                switch (note.isGroup, note.threadRoot != nil) {
                case (true, true): content.subtitle = "\(note.senderName) in a thread"
                case (true, false): content.subtitle = note.senderName
                case (false, true): content.subtitle = "In a thread"
                case (false, false): break
                }
                content.body = note.text
            } else {
                // Nothing about who or what; the chat shows it once opened.
                content.title = "Qchat"
                content.body = "New message"
            }
            content.sound = .default
            content.threadIdentifier = note.conversationId
            var info = ["conversationId": note.conversationId]
            if let thread = note.threadRoot { info["threadRoot"] = thread }
            content.userInfo = info
            center.add(UNNotificationRequest(identifier: note.messageId, content: content, trigger: nil))
        }
    }

    // MARK: - Reminders

    /// Their ids start with this, which the core sees to.
    private static let reminderPrefix = "reminder-"
    /// The system keeps 64 notifications to come for an app, and drops the rest.
    private static let mostToCome = 40

    /// The reminders on screen or waiting with the system, and how many more
    /// may be given to it. None where they can't be shown: the core isn't to
    /// think that they were.
    func reminders() async -> (has: [String], room: Int) {
        let toCome = await center.pendingNotificationRequests().map(\.identifier).filter { $0.hasPrefix(Self.reminderPrefix) }
        let shown = await center.deliveredNotifications().map(\.request.identifier).filter { $0.hasPrefix(Self.reminderPrefix) }
        let status = await center.notificationSettings().authorizationStatus
        let allowed = enabled && (status == .authorized || status == .provisional)
        return (toCome + shown, allowed ? max(0, Self.mostToCome - toCome.count) : 0)
    }

    /// Shows a reminder at its time, or at once if that has passed, in place
    /// of the one that's there for it.
    func show(_ reminder: Reminder) async {
        let content = UNMutableNotificationContent()
        // Nothing about who or what, for a locked chat or with that switched off.
        if reminder.locked || !previews {
            content.title = "Qchat"
            switch reminder.kind {
            case .saved: content.body = "Reminder"
            case .readyToSend: content.body = "A message is ready to send"
            case .notSent: content.body = "A message didn't go out"
            }
        } else {
            content.body = reminder.text
            switch reminder.kind {
            case .saved:
                content.title = "Reminder"
                // It has no name for one of ours but "You".
                let from = whoAndWhere(reminder.senderName, ours: reminder.senderName == "You", chat: reminder.title, isGroup: reminder.isGroup)
                content.body = "\(from): \(reminder.text)"
            case .readyToSend: content.title = "Your message to \(reminder.title) is ready to send"
            case .notSent: content.title = "Your message to \(reminder.title) didn't go out"
            }
        }
        content.sound = .default
        // Apart from the chat's own, which go once it's read.
        content.threadIdentifier = "reminders"
        var info: [String: Any] = ["reminderChat": reminder.conversationId, "reminderMessage": reminder.messageId]
        if reminder.kind == .saved {
            content.categoryIdentifier = Self.reminderCategory
            if let thread = reminder.threadRoot { info["threadRoot"] = thread }
        } else {
            info["waits"] = true
        }
        content.userInfo = info
        let wait = Date(ms: reminder.atMs).timeIntervalSinceNow
        let trigger = wait > 1 ? UNTimeIntervalNotificationTrigger(timeInterval: wait, repeats: false) : nil
        try? await center.add(UNNotificationRequest(identifier: reminder.id, content: content, trigger: trigger))
    }

    /// Takes reminders back, shown or not.
    func withdraw(reminders ids: [String]) {
        guard !ids.isEmpty else { return }
        center.removePendingNotificationRequests(withIdentifiers: ids)
        center.removeDeliveredNotifications(withIdentifiers: ids)
    }

    private func dropWaitingReminders() async {
        let ids = await center.pendingNotificationRequests().map(\.identifier).filter { $0.hasPrefix(Self.reminderPrefix) }
        center.removePendingNotificationRequests(withIdentifiers: ids)
    }

    // MARK: - Calls, and clearing

    /// The call that was told of last.
    @ObservationIgnored private var toldOfCall: String?

    /// Someone's calling while the app isn't in front; in front, the call
    /// itself shows. Once: it's read again with all that changes while it
    /// rings, and each time would sound again.
    func showCall(_ ongoing: OngoingCall) {
        let call = ongoing.call
        guard enabled, call.id != toldOfCall else { return }
        toldOfCall = call.id
        let what = call.video ? "video call" : "call"
        let content = UNMutableNotificationContent()
        content.title = previews ? ongoing.name : "Qchat"
        content.body = call.isGroup && previews ? "\(call.startedBy) started a \(what)" : "Incoming \(what)"
        content.sound = .default
        content.categoryIdentifier = call.isGroup ? Self.groupCallCategory : Self.callCategory
        content.userInfo = ["callId": call.id]
        center.add(UNNotificationRequest(identifier: "call-\(call.id)", content: content, trigger: nil))
    }

    func clearCall(_ id: String) {
        center.removeDeliveredNotifications(withIdentifiers: ["call-\(id)"])
    }

    /// The chat was opened: its notifications have done their job.
    func clear(conversationId: String) {
        Task {
            let delivered = await center.deliveredNotifications()
            let ids = delivered.filter { $0.request.content.threadIdentifier == conversationId }.map(\.request.identifier)
            if !ids.isEmpty { center.removeDeliveredNotifications(withIdentifiers: ids) }
        }
    }

    /// The messages with a notification on screen.
    func shownMessages() async -> [String] {
        await center.deliveredNotifications()
            .filter { $0.request.content.userInfo["conversationId"] != nil }
            .map(\.request.identifier)
    }

    func clear(messageIds: [String]) {
        if !messageIds.isEmpty { center.removeDeliveredNotifications(withIdentifiers: messageIds) }
    }

    func clearAll() {
        center.removeAllDeliveredNotifications()
        setBadge(0)
    }

    /// Unread messages on the app icon.
    func setBadge(_ count: Int) {
        guard enabled || count == 0 else { return }
        center.setBadgeCount(count) { _ in }
    }

    /// "New message" alerts from pushes, once the app has shown the messages themselves.
    private func removeDeliveredPushAlerts() {
        Task {
            let delivered = await center.deliveredNotifications()
            let ids = delivered.filter { $0.request.trigger is UNPushNotificationTrigger }.map(\.request.identifier)
            if !ids.isEmpty { center.removeDeliveredNotifications(withIdentifiers: ids) }
        }
    }
}

extension MessageNotifications: UNUserNotificationCenterDelegate {
    nonisolated func userNotificationCenter(
        _ center: UNUserNotificationCenter,
        willPresent notification: UNNotification
    ) async -> UNNotificationPresentationOptions {
        guard notification.request.trigger is UNPushNotificationTrigger else {
            return [.banner, .list, .sound]
        }
        // A wake-up while the app runs: it fetches and shows the messages itself.
        await MainActor.run { self.onPush?() }
        return []
    }

    /// Not the `async` one: that says it's done from any thread, and iOS ends
    /// the app when it isn't the main one.
    nonisolated func userNotificationCenter(
        _ center: UNUserNotificationCenter,
        didReceive response: UNNotificationResponse,
        withCompletionHandler done: @escaping () -> Void
    ) {
        let info = response.notification.request.content.userInfo
        let answer = Answer(
            action: response.actionIdentifier,
            callId: info["callId"] as? String,
            reminderChat: info["reminderChat"] as? String,
            reminderMessage: info["reminderMessage"] as? String,
            waits: info["waits"] as? Bool == true,
            conversationId: info["conversationId"] as? String,
            thread: info["threadRoot"] as? String
        )
        nonisolated(unsafe) let done = done
        Task { @MainActor in
            await self.took(answer)
            done()
        }
    }

    /// What was done with a notification, and what it's about.
    private struct Answer: Sendable {
        let action: String
        let callId: String?
        let reminderChat: String?
        let reminderMessage: String?
        let waits: Bool
        let conversationId: String?
        let thread: String?
    }

    private func took(_ answer: Answer) async {
        if let callId = answer.callId {
            // A plain tap only opens the app, where the call shows.
            if answer.action == Self.answerAction { onCall?(callId, true) }
            if answer.action == Self.declineAction { onCall?(callId, false) }
        } else if let chat = answer.reminderChat {
            if let message = answer.reminderMessage, answer.action == Self.doneAction {
                await onReminderDone?(message)
            } else if let message = answer.reminderMessage, let again = RemindAgain(rawValue: answer.action) {
                await onRemindAgain?(chat, message, again.date())
            } else if answer.waits {
                onOpen?(Place(conversationId: chat, waiting: true))
            } else {
                onOpen?(Place(conversationId: chat, thread: answer.thread, message: answer.reminderMessage))
            }
        } else if let conversationId = answer.conversationId {
            onOpen?(Place(conversationId: conversationId, thread: answer.thread))
        } else {
            onPush?()
        }
    }
}

/// Hands Apple's push registration results to `MessageNotifications`.
#if os(iOS)
final class AppDelegate: NSObject, UIApplicationDelegate {
    func application(
        _ application: UIApplication,
        didFinishLaunchingWithOptions launchOptions: [UIApplication.LaunchOptionsKey: Any]? = nil
    ) -> Bool {
        _ = MessageNotifications.shared
        return true
    }

    func application(_ application: UIApplication, didRegisterForRemoteNotificationsWithDeviceToken deviceToken: Data) {
        MessageNotifications.shared.didRegister(token: deviceToken)
    }

    func application(_ application: UIApplication, didFailToRegisterForRemoteNotificationsWithError error: Error) {
        MessageNotifications.shared.didFailToRegister(error)
    }
}

/// iOS wakes the app now and then to check for messages, as it sees fit: the
/// way to get notifications on an iPhone without push.
enum BackgroundRefresh {
    static let identifier = "com.qwantarc.messenger.refresh"

    static func schedule() {
        let request = BGAppRefreshTaskRequest(identifier: identifier)
        request.earliestBeginDate = Date(timeIntervalSinceNow: 15 * 60)
        try? BGTaskScheduler.shared.submit(request)
    }
}
#elseif os(macOS)
final class AppDelegate: NSObject, NSApplicationDelegate {
    func applicationWillFinishLaunching(_ notification: Notification) {
        _ = MessageNotifications.shared
    }

    func application(_ application: NSApplication, didRegisterForRemoteNotificationsWithDeviceToken deviceToken: Data) {
        MessageNotifications.shared.didRegister(token: deviceToken)
    }

    func application(_ application: NSApplication, didFailToRegisterForRemoteNotificationsWithError error: Error) {
        MessageNotifications.shared.didFailToRegister(error)
    }
}
#endif

/// When to be reminded again: the buttons on a reminder, after "Done".
enum RemindAgain: String, CaseIterable {
    case inAnHour = "remind-in-an-hour"
    case tomorrow = "remind-tomorrow"

    var title: String {
        switch self {
        case .inAnHour: "Remind me in an hour"
        case .tomorrow: "Remind me tomorrow"
        }
    }

    var symbol: String {
        switch self {
        case .inAnHour: "clock"
        case .tomorrow: "sun.max"
        }
    }

    /// Tomorrow is at nine in the morning.
    func date(from now: Date = .now) -> Date {
        switch self {
        case .inAnHour: return now.addingTimeInterval(3600)
        case .tomorrow:
            let calendar = Calendar.current
            let day = calendar.date(byAdding: .day, value: 1, to: calendar.startOfDay(for: now)) ?? now
            return calendar.date(bySettingHour: 9, minute: 0, second: 0, of: day) ?? day.addingTimeInterval(9 * 3600)
        }
    }
}
