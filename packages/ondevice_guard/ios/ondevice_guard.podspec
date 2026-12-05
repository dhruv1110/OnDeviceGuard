#
# To learn more about a Podspec see http://guides.cocoapods.org/syntax/podspec.html.
# Run `pod lib lint ondevice_guard.podspec` to validate before publishing.
#
Pod::Spec.new do |s|
  s.name             = 'ondevice_guard'
  s.version          = '0.1.0-beta.1'
  s.summary          = 'Local deterministic text PII and credential checks.'
  s.description      = <<-DESC
Shared Rust engine with explicit coverage, bounded evaluations and safe redaction.
                       DESC
  s.homepage         = 'https://github.com/dhruv1110/OnDeviceGuard'
  s.license          = { :file => '../LICENSE' }
  s.author           = { 'dhruv1110' => '9786653+dhruv1110@users.noreply.github.com' }
  s.source           = { :path => '.' }
  s.source_files = 'ondevice_guard/Sources/ondevice_guard/**/*'
  s.dependency 'Flutter'
  s.platform = :ios, '15.0'

  # Flutter.framework does not contain a i386 slice.
  s.pod_target_xcconfig = { 'DEFINES_MODULE' => 'YES', 'EXCLUDED_ARCHS[sdk=iphonesimulator*]' => 'i386' }
  s.swift_version = '5.0'
  s.vendored_frameworks = 'ondevice_guard/Frameworks/OnDeviceGuardFFI.xcframework'
  s.resource_bundles = {'ondevice_guard_privacy' => ['ondevice_guard/Sources/ondevice_guard/PrivacyInfo.xcprivacy', 'ondevice_guard/Sources/ondevice_guard/ThirdPartyNotices.txt']}

  # If your plugin requires a privacy manifest, for example if it uses any
  # required reason APIs, update the PrivacyInfo.xcprivacy file to describe your
  # plugin's privacy impact, and then uncomment this line. For more information,
  # see https://developer.apple.com/documentation/bundleresources/privacy_manifest_files
  # s.resource_bundles = {'ondevice_guard_privacy' => ['ondevice_guard/Sources/ondevice_guard/PrivacyInfo.xcprivacy']}
end
