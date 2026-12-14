#if os(iOS)
import Contacts
import Foundation
import GXKit

/// The `contacts` tool, through the Contacts framework.
final class ContactsService: @unchecked Sendable {
    private let store = CNContactStore()

    private var allowed: Bool {
        let s = CNContactStore.authorizationStatus(for: .contacts)
        if s == .authorized { return true }
        if #available(iOS 18.0, *), s == .limited { return true }
        return false
    }

    func authorize() async throws {
        if allowed { return }
        guard try await store.requestAccess(for: .contacts) else { throw notAllowed("Contacts") }
    }

    private static let brief: [CNKeyDescriptor] = [
        CNContactIdentifierKey, CNContactGivenNameKey, CNContactFamilyNameKey, CNContactOrganizationNameKey,
        CNContactPhoneNumbersKey, CNContactEmailAddressesKey,
    ].map { $0 as CNKeyDescriptor } + [CNContactFormatter.descriptorForRequiredKeys(for: .fullName)]

    private static let full: [CNKeyDescriptor] = ContactsService.brief + [
        CNContactNicknameKey, CNContactJobTitleKey, CNContactDepartmentNameKey, CNContactPostalAddressesKey,
        CNContactBirthdayKey, CNContactUrlAddressesKey, CNContactMiddleNameKey,
    ].map { $0 as CNKeyDescriptor }

    func run(_ action: String, _ a: DeviceArgs) async throws -> JSONValue {
        guard allowed else { throw notAllowed("Contacts") }
        switch action {
        case "search":
            let q = try a.require("query")
            let digits = q.filter(\.isNumber)
            let pred: NSPredicate
            if q.contains("@") {
                pred = CNContact.predicateForContacts(matchingEmailAddress: q)
            } else if digits.count >= 3, q.allSatisfy({ $0.isNumber || " +-().".contains($0) }) {
                pred = CNContact.predicateForContacts(matching: CNPhoneNumber(stringValue: q))
            } else {
                pred = CNContact.predicateForContacts(matchingName: q)
            }
            let found = try store.unifiedContacts(matching: pred, keysToFetch: Self.brief)
            let limit = a.limit(default: 25)
            var out: [String: JSONValue] = ["contacts": .array(found.prefix(limit).map { json($0, full: false) })]
            if found.count > limit { out["more"] = .number(Double(found.count - limit)) }
            return .object(out)
        case "get":
            return json(try contact(a.require("id"), Self.full), full: true)
        case "create":
            let c = CNMutableContact()
            try apply(a, to: c)
            if c.givenName.isEmpty, c.familyName.isEmpty, c.organizationName.isEmpty {
                throw DeviceError("a contact needs given_name, family_name or organization")
            }
            let save = CNSaveRequest()
            save.add(c, toContainerWithIdentifier: nil)
            try store.execute(save)
            return json(c, full: true)
        case "update":
            guard let c = try contact(a.require("id"), Self.full).mutableCopy() as? CNMutableContact else { throw DeviceError("cannot change this contact") }
            try apply(a, to: c)
            let save = CNSaveRequest()
            save.update(c)
            try store.execute(save)
            return json(c, full: true)
        case "delete":
            guard let c = try contact(a.require("id"), Self.brief).mutableCopy() as? CNMutableContact else { throw DeviceError("cannot delete this contact") }
            let name = CNContactFormatter.string(from: c, style: .fullName) ?? ""
            let save = CNSaveRequest()
            save.delete(c)
            try store.execute(save)
            return ["deleted": .string(name)]
        default:
            throw unknownAction("contacts", action)
        }
    }

    private func contact(_ id: String, _ keys: [CNKeyDescriptor]) throws -> CNContact {
        do {
            return try store.unifiedContact(withIdentifier: id, keysToFetch: keys)
        } catch {
            throw DeviceError("no contact with id \(id); search gives the ids")
        }
    }

    private func apply(_ a: DeviceArgs, to c: CNMutableContact) throws {
        if a.has("given_name") { c.givenName = a.string("given_name") ?? "" }
        if a.has("family_name") { c.familyName = a.string("family_name") ?? "" }
        if a.has("nickname") { c.nickname = a.string("nickname") ?? "" }
        if a.has("organization") { c.organizationName = a.string("organization") ?? "" }
        if a.has("job_title") { c.jobTitle = a.string("job_title") ?? "" }
        if let phones = a.labelled("phones") {
            c.phoneNumbers = phones.map { CNLabeledValue(label: label($0.label, phone: true), value: CNPhoneNumber(stringValue: $0.value)) }
        }
        if let emails = a.labelled("emails") {
            c.emailAddresses = emails.map { CNLabeledValue(label: label($0.label, phone: false), value: $0.value as NSString) }
        }
        if a.has("birthday") {
            if let b = a.string("birthday") {
                let p = b.split(separator: "-", omittingEmptySubsequences: true).compactMap { Int($0) }
                switch (b.hasPrefix("--"), p.count) {
                case (true, 2): c.birthday = DateComponents(month: p[0], day: p[1])
                case (false, 3): c.birthday = DateComponents(year: p[0], month: p[1], day: p[2])
                default: throw DeviceError("birthday must be YYYY-MM-DD or --MM-DD")
                }
            } else {
                c.birthday = nil
            }
        }
    }

    private func label(_ l: String?, phone: Bool) -> String? {
        guard let l = l?.trimmingCharacters(in: .whitespaces), !l.isEmpty else { return phone ? CNLabelPhoneNumberMobile : CNLabelHome }
        switch l.lowercased() {
        case "home": return CNLabelHome
        case "work": return CNLabelWork
        case "other": return CNLabelOther
        case "mobile", "cell": return phone ? CNLabelPhoneNumberMobile : l
        case "iphone": return phone ? CNLabelPhoneNumberiPhone : l
        case "main": return phone ? CNLabelPhoneNumberMain : l
        default: return l
        }
    }

    private func items<T: NSCopying & NSSecureCoding>(_ list: [CNLabeledValue<T>], _ value: (T) -> String) -> JSONValue {
        .array(list.map { lv in
            var o: [String: JSONValue] = ["value": .string(value(lv.value))]
            if let l = lv.label { o["label"] = .string(CNLabeledValue<T>.localizedString(forLabel: l)) }
            return .object(o)
        })
    }

    private func json(_ c: CNContact, full: Bool) -> JSONValue {
        var o: [String: JSONValue] = [
            "id": .string(c.identifier),
            "name": .string(CNContactFormatter.string(from: c, style: .fullName) ?? [c.givenName, c.familyName].joined(separator: " ")),
        ]
        if !c.organizationName.isEmpty { o["organization"] = .string(c.organizationName) }
        if !c.phoneNumbers.isEmpty { o["phones"] = items(c.phoneNumbers) { $0.stringValue } }
        if !c.emailAddresses.isEmpty { o["emails"] = items(c.emailAddresses) { $0 as String } }
        guard full else { return .object(o) }
        if !c.givenName.isEmpty { o["given_name"] = .string(c.givenName) }
        if !c.familyName.isEmpty { o["family_name"] = .string(c.familyName) }
        if c.isKeyAvailable(CNContactNicknameKey), !c.nickname.isEmpty { o["nickname"] = .string(c.nickname) }
        if c.isKeyAvailable(CNContactJobTitleKey), !c.jobTitle.isEmpty { o["job_title"] = .string(c.jobTitle) }
        if c.isKeyAvailable(CNContactPostalAddressesKey), !c.postalAddresses.isEmpty {
            o["addresses"] = items(c.postalAddresses) { CNPostalAddressFormatter.string(from: $0, style: .mailingAddress).replacingOccurrences(of: "\n", with: ", ") }
        }
        if c.isKeyAvailable(CNContactUrlAddressesKey), !c.urlAddresses.isEmpty { o["urls"] = items(c.urlAddresses) { $0 as String } }
        if c.isKeyAvailable(CNContactBirthdayKey), let b = c.birthday, let m = b.month, let d = b.day {
            o["birthday"] = .string(b.year.map { String(format: "%04d-%02d-%02d", $0, m, d) } ?? String(format: "--%02d-%02d", m, d))
        }
        return .object(o)
    }
}
#endif
