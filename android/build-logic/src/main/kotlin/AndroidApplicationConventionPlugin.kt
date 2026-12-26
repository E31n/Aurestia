import com.android.build.api.dsl.ApplicationExtension
import org.gradle.api.Plugin
import org.gradle.api.Project
import org.gradle.kotlin.dsl.configure

class AndroidApplicationConventionPlugin : Plugin<Project> {
    override fun apply(target: Project) = with(target) {
        pluginManager.apply("com.android.application")

        extensions.configure<ApplicationExtension> {
            configureCommonAndroid(this)

            defaultConfig {
                targetSdk = libs.intVersion("targetSdk")
                ndk.abiFilters.addAll(listOf("arm64-v8a", "x86_64"))
            }

            buildTypes {
                release {
                    ndk.debugSymbolLevel = "FULL"
                    isMinifyEnabled = true
                    isShrinkResources = true
                    proguardFiles(
                        getDefaultProguardFile("proguard-android-optimize.txt"),
                        "proguard-rules.pro",
                    )
                }
            }
        }
    }
}
