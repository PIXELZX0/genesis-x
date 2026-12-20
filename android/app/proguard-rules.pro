# kotlinx.serialization keeps its generated serializers through its own rules.
-keepattributes *Annotation*, InnerClasses
-dontnote kotlinx.serialization.**
# OkHttp's optional platform integrations.
-dontwarn org.conscrypt.**
-dontwarn org.bouncycastle.**
-dontwarn org.openjsse.**
