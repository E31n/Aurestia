-keep, includedescriptorclasses class org.rustls.platformverifier.** { *; }
-keep class dev.aurestia.bridge.Verifier { *; }
-keep class uniffi.au_ffi.** { *; }
-keep class com.sun.jna.** { *; }
-keep class * extends com.sun.jna.Structure { *; }

# JNA's desktop AWT helpers reference these classes even in the Android AAR.
# Keep missing-class checks enabled for the bridge and all other dependencies.
-dontwarn java.awt.Component
-dontwarn java.awt.GraphicsEnvironment
-dontwarn java.awt.HeadlessException
-dontwarn java.awt.Window
