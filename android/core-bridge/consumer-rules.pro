# Keep JNA runtime and generated UniFFI bindings for libyadori_ffi.so
-keep class com.sun.jna.** { *; }
-keep class * implements com.sun.jna.** { *; }
-keepclassmembers class * extends com.sun.jna.Structure {
    public <fields>;
    public <init>(...);
}
-keep class uniffi.yadori_ffi.** { *; }
-dontwarn java.awt.**
-dontwarn com.sun.jna.**
