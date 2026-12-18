pluginManagement {
    repositories {
        google {
            content {
                includeGroupByRegex("com\\.android.*")
                includeGroupByRegex("com\\.google.*")
                includeGroupByRegex("androidx.*")
            }
        }
        mavenCentral()
        gradlePluginPortal()
    }
}

dependencyResolutionManagement {
    repositoriesMode.set(RepositoriesMode.FAIL_ON_PROJECT_REPOS)
    repositories {
        google()
        mavenCentral()
        // Only LiveKit's fork of Twilio's AudioSwitch, which isn't elsewhere.
        maven("https://jitpack.io") { content { includeModule("com.github.davidliu", "audioswitch") } }
    }
}

rootProject.name = "Messenger"
include(":app", ":core")
