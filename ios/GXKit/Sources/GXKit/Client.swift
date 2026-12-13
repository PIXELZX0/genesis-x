import Foundation
#if canImport(FoundationNetworking)
import FoundationNetworking
#endif

/// How the app proves who it is to a server: the session a password sign-in returns
/// (sent as the panel's `gx_session` cookie) or an API key (Bearer).
public enum GXAuth: Codable, Hashable, Sendable {
    case session(String)
    case apiKey(String)

    var headers: [String: String] {
        switch self {
        case .session(let tok): return ["Cookie": "\(sessionCookie)=\(tok)"]
        case .apiKey(let key): return ["Authorization": "Bearer \(key)"]
        }
    }

    public var isAPIKey: Bool {
        if case .apiKey = self { return true }
        return false
    }
}

let sessionCookie = "gx_session"

/// A failed request: the HTTP status and the server's `error` text.
public struct GXError: Error, LocalizedError, Equatable, Sendable {
    public let status: Int
    public let message: String

    public init(status: Int, message: String) {
        self.status = status
        self.message = message
    }

    public var errorDescription: String? { message }
    public var isUnauthorized: Bool { status == 401 }
    /// The vault needs the person's password or a passkey again (HTTP 423).
    public var isVaultLocked: Bool { status == 423 }
    /// The request never got an answer (no network, wrong address, TLS failure).
    public var isNetwork: Bool { status == 0 }
}

/// An empty JSON object, for POSTs that take no fields.
public struct Empty: Codable, Sendable {
    public init() {}
}

/// What `/api/auth/options` says about a server before anyone signs in.
public struct ServerOptions: Codable, Sendable, Hashable {
    public let signup: Bool
    public let password_reset: Bool
    /// Missing on servers before the mobile app existed.
    public let version: String?
}

/// Talks to one Genesis X control plane over HTTP. Cookies are handled by hand, so
/// several servers and accounts never share a cookie jar.
public final class GXClient: @unchecked Sendable {
    public let baseURL: URL
    public let auth: GXAuth?
    let session: URLSession

    public init(baseURL: URL, auth: GXAuth?) {
        self.baseURL = baseURL
        self.auth = auth
        let cfg = URLSessionConfiguration.ephemeral
        cfg.httpCookieStorage = nil
        cfg.httpShouldSetCookies = false
        cfg.timeoutIntervalForRequest = 30
        session = URLSession(configuration: cfg)
    }

    public func with(auth: GXAuth?) -> GXClient { GXClient(baseURL: baseURL, auth: auth) }

    /// Turns what someone typed ("gx.acme.io", "10.0.0.5:8080", "https://x/") into a
    /// base URL. Without a scheme, plain hosts get https and addresses with a port or on
    /// the local network get http.
    public static func normalize(_ input: String) -> URL? {
        var s = input.trimmingCharacters(in: .whitespacesAndNewlines)
        while s.hasSuffix("/") { s.removeLast() }
        if s.isEmpty { return nil }
        if !s.contains("://") {
            let host = s.split(separator: "/").first.map(String.init) ?? s
            let local = host.contains(":") || host.hasPrefix("localhost") || host.hasSuffix(".local")
                || host.split(separator: ".").count == 4 && host.allSatisfy { $0.isNumber || $0 == "." || $0 == ":" }
            s = (local ? "http://" : "https://") + s
        }
        guard let u = URL(string: s), let scheme = u.scheme?.lowercased(), scheme == "http" || scheme == "https", u.host != nil else { return nil }
        return u
    }

    /// "gx.acme.io" or "10.0.0.5:8080": the address without scheme, for display.
    public var displayHost: String { Self.displayHost(baseURL) }

    public static func displayHost(_ url: URL) -> String {
        var s = url.host ?? url.absoluteString
        if let p = url.port { s += ":\(p)" }
        if !url.path.isEmpty && url.path != "/" { s += url.path }
        return s
    }

    public func url(_ path: String, query: [String: String?] = [:]) -> URL {
        var c = URLComponents(url: baseURL, resolvingAgainstBaseURL: false)!
        let base = c.path.hasSuffix("/") ? String(c.path.dropLast()) : c.path
        c.path = base + path
        let items = query.compactMap { k, v in v.map { URLQueryItem(name: k, value: $0) } }.sorted { $0.name < $1.name }
        c.queryItems = items.isEmpty ? nil : items
        // `+` in a query value would read as a space.
        c.percentEncodedQuery = c.percentEncodedQuery?.replacingOccurrences(of: "+", with: "%2B")
        return c.url!
    }

    func makeRequest(_ method: String, _ path: String, query: [String: String?] = [:], body: Data?, headers: [String: String] = [:]) -> URLRequest {
        var r = URLRequest(url: url(path, query: query))
        r.httpMethod = method
        r.setValue("application/json", forHTTPHeaderField: "Accept")
        if let body {
            r.httpBody = body
            r.setValue("application/json", forHTTPHeaderField: "Content-Type")
        }
        for (k, v) in auth?.headers ?? [:] { r.setValue(v, forHTTPHeaderField: k) }
        for (k, v) in headers { r.setValue(v, forHTTPHeaderField: k) }
        return r
    }

    /// Sends a request and returns the body of a 2xx answer; anything else throws `GXError`.
    public func send(_ method: String, _ path: String, query: [String: String?] = [:], json body: (any Encodable)? = nil,
                     headers: [String: String] = [:]) async throws -> (Data, HTTPURLResponse) {
        let data = try body.map { try JSONEncoder().encode(AnyEncodable($0)) }
        let req = makeRequest(method, path, query: query, body: data ?? (method == "GET" || method == "DELETE" ? nil : Data("{}".utf8)), headers: headers)
        let (d, resp) = try await perform(req)
        guard (200..<300).contains(resp.statusCode) else { throw Self.error(resp.statusCode, d) }
        return (d, resp)
    }

    func perform(_ req: URLRequest) async throws -> (Data, HTTPURLResponse) {
        try await withCheckedThrowingContinuation { cont in
            let task = session.dataTask(with: req) { d, r, e in
                if let e {
                    cont.resume(throwing: GXError(status: 0, message: e.localizedDescription))
                } else if let r = r as? HTTPURLResponse {
                    cont.resume(returning: (d ?? Data(), r))
                } else {
                    cont.resume(throwing: GXError(status: 0, message: "no response"))
                }
            }
            task.resume()
        }
    }

    static func error(_ status: Int, _ data: Data) -> GXError {
        let text = String(decoding: data, as: UTF8.self)
        if let v = try? JSONDecoder().decode(JSONValue.self, from: data), let m = v["error"]?.string {
            return GXError(status: status, message: m)
        }
        let fallback = HTTPURLResponse.localizedString(forStatusCode: status)
        return GXError(status: status, message: text.isEmpty || text.count > 300 ? fallback : text)
    }

    static func decode<T: Decodable>(_ data: Data) throws -> T {
        if T.self == Empty.self { return Empty() as! T }
        do {
            return try JSONDecoder().decode(T.self, from: data.isEmpty ? Data("null".utf8) : data)
        } catch {
            throw GXError(status: -1, message: "unexpected response: \(describe(error))")
        }
    }

    static func describe(_ e: Error) -> String {
        guard let e = e as? DecodingError else { return "\(e)" }
        func path(_ c: [CodingKey]) -> String { c.map { $0.intValue.map(String.init) ?? $0.stringValue }.joined(separator: ".") }
        switch e {
        case .keyNotFound(let k, let c): return "missing \(path(c.codingPath + [k]))"
        case .typeMismatch(_, let c), .valueNotFound(_, let c), .dataCorrupted(let c): return "bad value at \(path(c.codingPath))"
        @unknown default: return "\(e)"
        }
    }

    public func get<T: Decodable>(_ path: String, query: [String: String?] = [:]) async throws -> T {
        try Self.decode(try await send("GET", path, query: query).0)
    }

    @discardableResult
    public func post<T: Decodable>(_ path: String, _ body: (any Encodable)? = Empty()) async throws -> T {
        try Self.decode(try await send("POST", path, json: body).0)
    }

    @discardableResult
    public func patch<T: Decodable>(_ path: String, _ body: any Encodable) async throws -> T {
        try Self.decode(try await send("PATCH", path, json: body).0)
    }

    @discardableResult
    public func put<T: Decodable>(_ path: String, _ body: any Encodable) async throws -> T {
        try Self.decode(try await send("PUT", path, json: body).0)
    }

    @discardableResult
    public func delete<T: Decodable>(_ path: String) async throws -> T {
        try Self.decode(try await send("DELETE", path).0)
    }

    /// Uploads raw bytes (an attachment) and decodes the answer.
    public func upload<T: Decodable>(_ path: String, query: [String: String?] = [:], data: Data, contentType: String) async throws -> T {
        var req = makeRequest("POST", path, query: query, body: data)
        req.setValue(contentType, forHTTPHeaderField: "Content-Type")
        req.timeoutInterval = 300
        let (d, resp) = try await perform(req)
        guard (200..<300).contains(resp.statusCode) else {
            throw resp.statusCode == 413 ? GXError(status: 413, message: "The file is too large.") : Self.error(resp.statusCode, d)
        }
        return try Self.decode(d)
    }

    /// Uploads a file from disk without reading it into memory (attachments can be
    /// hundreds of MB), and decodes the answer.
    public func upload<T: Decodable>(_ path: String, query: [String: String?] = [:], file: URL, contentType: String) async throws -> T {
        var req = makeRequest("POST", path, query: query, body: nil)
        req.setValue(contentType, forHTTPHeaderField: "Content-Type")
        // Long enough for a large file on a slow uplink; the timer restarts with every packet.
        req.timeoutInterval = 600
        let (d, resp): (Data, HTTPURLResponse) = try await withCheckedThrowingContinuation { cont in
            let task = session.uploadTask(with: req, fromFile: file) { d, r, e in
                if let e {
                    cont.resume(throwing: GXError(status: 0, message: e.localizedDescription))
                } else if let r = r as? HTTPURLResponse {
                    cont.resume(returning: (d ?? Data(), r))
                } else {
                    cont.resume(throwing: GXError(status: 0, message: "no response"))
                }
            }
            task.resume()
        }
        guard (200..<300).contains(resp.statusCode) else {
            throw resp.statusCode == 413 ? GXError(status: 413, message: "The file is too large.") : Self.error(resp.statusCode, d)
        }
        return try Self.decode(d)
    }

    /// Downloads a body as bytes (an attachment).
    public func download(_ path: String) async throws -> Data {
        try await send("GET", path).0
    }

    /// Downloads a body straight into a file at `to`, replacing it (large attachments).
    public func download(_ path: String, to destination: URL) async throws {
        let req = makeRequest("GET", path, body: nil)
        try await withCheckedThrowingContinuation { (cont: CheckedContinuation<Void, Error>) in
            let task = session.downloadTask(with: req) { tmp, r, e in
                if let e {
                    return cont.resume(throwing: GXError(status: 0, message: e.localizedDescription))
                }
                guard let r = r as? HTTPURLResponse, let tmp else {
                    return cont.resume(throwing: GXError(status: 0, message: "no response"))
                }
                guard (200..<300).contains(r.statusCode) else {
                    let body = (try? Data(contentsOf: tmp)) ?? Data()
                    return cont.resume(throwing: Self.error(r.statusCode, body))
                }
                do {
                    // The system removes `tmp` when this returns, so move it now.
                    try? FileManager.default.removeItem(at: destination)
                    try FileManager.default.moveItem(at: tmp, to: destination)
                    cont.resume()
                } catch {
                    cont.resume(throwing: error)
                }
            }
            task.resume()
        }
    }

    /// How large chat files may be (Admin › Settings › Files in the panel).
    public func fileLimits() async throws -> FileLimits {
        try await get("/api/system/files")
    }

    /// Plain text or a file body (skill export, run export).
    public func getText(_ path: String, query: [String: String?] = [:]) async throws -> String {
        String(decoding: try await send("GET", path, query: query).0, as: UTF8.self)
    }

    // MARK: Accounts

    public func options() async throws -> ServerOptions {
        try await get("/api/auth/options")
    }

    /// Signs in with a password and returns the session token the server set as a cookie.
    public func login(email: String, password: String) async throws -> String {
        struct Body: Encodable { let email: String; let password: String }
        let (_, resp) = try await send("POST", "/api/auth/login", json: Body(email: email, password: password))
        return try Self.sessionToken(resp)
    }

    public func register(email: String, name: String, password: String, invite: String?) async throws -> String {
        struct Body: Encodable { let email: String; let name: String; let password: String; let invite: String? }
        let (_, resp) = try await send("POST", "/api/auth/register", json: Body(email: email, name: name, password: password, invite: invite))
        return try Self.sessionToken(resp)
    }

    /// Sets a new password with the token from a reset email; signs in like `login`.
    public func resetPassword(token: String, password: String) async throws -> String {
        struct Body: Encodable { let token: String; let password: String }
        let (_, resp) = try await send("POST", "/api/auth/password/reset", json: Body(token: token, password: password))
        return try Self.sessionToken(resp)
    }

    public func forgotPassword(email: String) async throws {
        struct Body: Encodable { let email: String }
        _ = try await send("POST", "/api/auth/password/forgot", json: Body(email: email))
    }

    public func logout() async {
        _ = try? await send("POST", "/api/auth/logout")
    }

    static func sessionToken(_ resp: HTTPURLResponse) throws -> String {
        let headers = resp.allHeaderFields
        for (k, v) in headers {
            guard let k = k as? String, k.lowercased() == "set-cookie", let v = v as? String else { continue }
            // Several cookies may be folded into one header with commas.
            for part in v.components(separatedBy: CharacterSet(charactersIn: ",;")) {
                let kv = part.trimmingCharacters(in: .whitespaces)
                if kv.hasPrefix("\(sessionCookie)="), case let tok = String(kv.dropFirst(sessionCookie.count + 1)), !tok.isEmpty {
                    return tok
                }
            }
        }
        throw GXError(status: -1, message: "the server did not start a session")
    }

    // MARK: WebSockets

    /// The request that opens a WebSocket at `path`, with this client's credentials.
    public func socketRequest(_ path: String, query: [String: String?] = [:], protocols: [String] = []) -> URLRequest {
        var c = URLComponents(url: url(path, query: query), resolvingAgainstBaseURL: false)!
        c.scheme = c.scheme == "https" ? "wss" : "ws"
        var r = URLRequest(url: c.url!)
        for (k, v) in auth?.headers ?? [:] { r.setValue(v, forHTTPHeaderField: k) }
        if !protocols.isEmpty { r.setValue(protocols.joined(separator: ", "), forHTTPHeaderField: "Sec-WebSocket-Protocol") }
        return r
    }

    public func socket(_ path: String, query: [String: String?] = [:], protocols: [String] = []) -> GXSocket {
        GXSocket(task: session.webSocketTask(with: socketRequest(path, query: query, protocols: protocols)))
    }
}

/// Type-erases an Encodable so request bodies can be any value.
struct AnyEncodable: Encodable {
    let value: any Encodable
    init(_ value: any Encodable) { self.value = value }
    func encode(to encoder: Encoder) throws { try value.encode(to: encoder) }
}

/// One WebSocket connection. `messages` yields what arrives until it closes.
public final class GXSocket: @unchecked Sendable {
    public enum Message: Sendable {
        case text(String)
        case data(Data)
    }

    let task: URLSessionWebSocketTask

    init(task: URLSessionWebSocketTask) {
        self.task = task
    }

    /// Opens the connection and streams its messages; the stream ends when it closes.
    public func messages() -> AsyncThrowingStream<Message, Error> {
        task.resume()
        let task = self.task
        return AsyncThrowingStream { cont in
            Pump(task: task, cont: cont).next()
            cont.onTermination = { _ in task.cancel(with: .normalClosure, reason: nil) }
        }
    }

    /// Receives one message after another into a stream.
    private final class Pump: @unchecked Sendable {
        let task: URLSessionWebSocketTask
        let cont: AsyncThrowingStream<Message, Error>.Continuation

        init(task: URLSessionWebSocketTask, cont: AsyncThrowingStream<Message, Error>.Continuation) {
            self.task = task
            self.cont = cont
        }

        func next() {
            task.receive { [self] result in
                switch result {
                case .failure(let e):
                    // The server closed it: the receive still fails (with -1005 on
                    // Linux, "not connected" on Apple), but the stream simply ends.
                    if task.closeCode != .invalid { cont.finish() } else { cont.finish(throwing: e) }
                case .success(let m):
                    switch m {
                    case .string(let s): cont.yield(.text(s))
                    case .data(let d): cont.yield(.data(d))
                    @unknown default: break
                    }
                    next()
                }
            }
        }
    }

    public func send(text: String) async throws {
        try await task.send(.string(text))
    }

    public func send(data: Data) async throws {
        try await task.send(.data(data))
    }

    public func close() {
        task.cancel(with: .normalClosure, reason: nil)
    }

    /// Why the server closed the connection, when it said.
    public var closeReason: String? {
        task.closeReason.flatMap { String(data: $0, encoding: .utf8) }.flatMap { $0.isEmpty ? nil : $0 }
    }
}
