package dev.murmur.ui

import android.app.Activity
import dev.murmur.MurmurApp
import dev.murmur.data.AppStyles
import dev.murmur.data.WritingStyle
import dev.murmur.policy.AppCategorizer.Category

/** "Style in <app>": the result first ("Casual"), the group it comes from below. One pick saves. */
object AppStyleDialog {
    /** [label]: the app's name. [onSaved]: after a change, not when the same one was picked. */
    internal fun show(a: Activity, ui: DevUi, pkg: String, label: String, onSaved: () -> Unit) {
        val s = MurmurApp.of(a).settings.load()
        val rows = AppStyles.GROUPS.map { (c, name) ->
            DevUi.Choice(c, if (c == Category.CODE) name else WritingStyle.name(s.styles.forCategory(c.coreName)), LIKE.getValue(c))
        }
        ui.choose("Style in $label", rows, AppStyles.groupOf(pkg, s.appBuckets)) { c ->
            // The built-in group needs no entry, and then follows the built-in list.
            val saved = SettingsActivity.applySettings(a) {
                copy(appBuckets = if (c == AppStyles.suggested(pkg)) AppStyles.remove(appBuckets, pkg) else AppStyles.set(appBuckets, pkg, c))
            }
            if (saved) onSaved()
        }
    }

    private val LIKE = mapOf(
        Category.PERSONAL to "Like personal messages", Category.WORK to "Like work messages", Category.EMAIL to "Like email",
        Category.OTHER to "Like everything else", Category.CODE to "Commands and code names",
    )
}
