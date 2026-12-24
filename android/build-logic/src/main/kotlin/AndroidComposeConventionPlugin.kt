import com.android.build.api.dsl.ApplicationExtension
import com.android.build.api.dsl.CommonExtension
import com.android.build.api.dsl.LibraryExtension
import org.gradle.api.Plugin
import org.gradle.api.Project
import org.gradle.api.plugins.AppliedPlugin
import org.gradle.kotlin.dsl.dependencies

class AndroidComposeConventionPlugin : Plugin<Project> {
    override fun apply(target: Project) = with(target) {
        var androidPluginApplied = false

        val enableCompose: (AppliedPlugin) -> Unit = {
            if (!androidPluginApplied) {
                androidPluginApplied = true
                pluginManager.apply("org.jetbrains.kotlin.plugin.compose")

                val androidExtension = extensions.findByType(ApplicationExtension::class.java)
                    ?: extensions.findByType(LibraryExtension::class.java)
                checkNotNull(androidExtension) {
                    "aurestia.android.compose expected an Android extension on project '$path'."
                }
                configureCompose(androidExtension)
            }
        }

        pluginManager.withPlugin("com.android.application", enableCompose)
        pluginManager.withPlugin("com.android.library", enableCompose)

        afterEvaluate {
            check(androidPluginApplied) {
                "aurestia.android.compose requires com.android.application or com.android.library on project '$path'."
            }
        }
    }

    private fun Project.configureCompose(extension: CommonExtension) {
        extension.buildFeatures.compose = true
        extension.testOptions.unitTests.isIncludeAndroidResources = true

        val catalog = libs
        dependencies {
            val bom = catalog.findLibrary("androidx-compose-bom").get()
            add("implementation", platform(bom))
            add("implementation", catalog.findLibrary("androidx-compose-runtime").get())
            add("implementation", catalog.findLibrary("androidx-compose-foundation").get())
            add("implementation", catalog.findLibrary("androidx-compose-ui").get())
            add("implementation", catalog.findLibrary("androidx-compose-ui-tooling-preview").get())
            add("implementation", catalog.findLibrary("androidx-compose-material3").get())
            add("debugImplementation", catalog.findLibrary("androidx-compose-ui-tooling").get())
        }
    }
}
