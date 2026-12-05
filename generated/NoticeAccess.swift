// Project-authored convenience API; the generated bindings are in OnDeviceGuard.swift.
import Foundation

public enum NoticeAccessError: Error { case unavailable }

/// Local, bundled third-party attributions for a host application's licenses UI.
public func thirdPartyNotices() throws -> String {
    guard let url = Bundle.module.url(forResource: "ThirdPartyNotices", withExtension: "txt") else {
        throw NoticeAccessError.unavailable
    }
    return try String(contentsOf: url, encoding: .utf8)
}
