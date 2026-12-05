# JNA resolves generated interface methods and native function names by reflection.
-keep class com.sun.jna.** { *; }
-keep class io.github.dhruv1110.ondeviceguard.** { *; }
# Optional desktop AWT helpers are unreachable on Android. See JNA's Android FAQ.
-dontwarn java.awt.Component
-dontwarn java.awt.GraphicsEnvironment
-dontwarn java.awt.HeadlessException
-dontwarn java.awt.Window
