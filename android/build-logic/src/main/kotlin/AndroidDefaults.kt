import com.android.build.api.dsl.CommonExtension
import org.gradle.api.JavaVersion
import org.gradle.api.Project
import org.gradle.api.artifacts.VersionCatalog
import org.gradle.api.artifacts.VersionCatalogsExtension
import org.gradle.api.tasks.testing.Test
import org.gradle.kotlin.dsl.configure
import org.gradle.kotlin.dsl.getByType
import org.gradle.kotlin.dsl.withType
import org.jetbrains.kotlin.gradle.dsl.JvmTarget
import org.jetbrains.kotlin.gradle.dsl.KotlinAndroidExtension
import java.io.File

internal val Project.libs: VersionCatalog
    get() = extensions.getByType<VersionCatalogsExtension>().named("libs")

internal fun VersionCatalog.intVersion(alias: String): Int =
    findVersion(alias).get().requiredVersion.toInt()

internal fun VersionCatalog.stringVersion(alias: String): String =
    findVersion(alias).get().requiredVersion

internal fun Project.configureCommonAndroid(extension: CommonExtension) {
    val catalog = libs
    val javaVersion = catalog.stringVersion("java")
    val compileSdkMajor = catalog.intVersion("compileSdk")
    val compileSdkMinor = catalog.intVersion("compileSdkMinor")

    extension.apply {
        compileSdk {
            version = release(compileSdkMajor) {
                minorApiLevel = compileSdkMinor
            }
        }

        defaultConfig.minSdk = catalog.intVersion("minSdk")

        compileOptions.apply {
            sourceCompatibility = JavaVersion.toVersion(javaVersion)
            targetCompatibility = JavaVersion.toVersion(javaVersion)
        }

        buildFeatures.apply {
            aidl = false
            buildConfig = false
            resValues = false
            shaders = false
        }
    }

    extensions.configure<KotlinAndroidExtension> {
        compilerOptions {
            jvmTarget.set(JvmTarget.fromTarget(javaVersion))
        }
    }

    val gradleUserHome = gradle.gradleUserHomeDir
    val robolectricM2 = File(gradleUserHome, "m2").absolutePath
    val tempOverride = providers.environmentVariable("TMP").orNull
        ?.takeIf { it.isNotBlank() }

    tasks.withType<Test>().configureEach {
        // Keep Robolectric's android-all cache under GRADLE_USER_HOME instead of ~/.m2 on C:.
        systemProperty("maven.repo.local", robolectricM2)
        if (tempOverride != null) {
            systemProperty("java.io.tmpdir", tempOverride)
        }
    }
}
