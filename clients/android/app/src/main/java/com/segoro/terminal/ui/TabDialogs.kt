package com.segoro.terminal.ui

import android.app.Activity
import android.app.AlertDialog
import android.text.InputType
import android.view.WindowManager
import android.widget.EditText
import android.widget.LinearLayout

/** Long-press menu and rename prompt for terminal tabs. */
object TabDialogs {
    fun showMenu(
        activity: Activity,
        name: String,
        canClose: Boolean,
        onRename: () -> Unit,
        onDuplicate: () -> Unit,
        onClose: () -> Unit
    ) {
        val items = ArrayList<Pair<String, () -> Unit>>().apply {
            add("Rename tab" to onRename)
            add("Duplicate tab" to onDuplicate)
            if (canClose) add("Close tab" to onClose)
        }
        val dialog = AlertDialog.Builder(activity, android.R.style.Theme_DeviceDefault_Dialog_Alert)
            .setTitle(name)
            .setItems(items.map { it.first }.toTypedArray()) { _, which -> items[which].second() }
            .show()
        TerminalTheme.styleDialog(activity, dialog)
    }

    /** [onName] gets the typed text; empty text means "use the automatic name". */
    fun showRename(activity: Activity, customName: String?, autoName: String, onName: (String) -> Unit) {
        val field = TerminalTheme.styleInput(
            activity,
            EditText(activity).apply {
                hint = autoName
                isSingleLine = true
                inputType = InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_FLAG_NO_SUGGESTIONS
                setText(customName.orEmpty())
                selectAll()
            }
        )
        val wrap = LinearLayout(activity).apply {
            orientation = LinearLayout.VERTICAL
            setPadding(TerminalTheme.dp(activity, 20), TerminalTheme.dp(activity, 12), TerminalTheme.dp(activity, 20), 0)
            addView(field)
        }
        val dialog = AlertDialog.Builder(activity, android.R.style.Theme_DeviceDefault_Dialog_Alert)
            .setTitle("Rename tab")
            .setMessage("Leave empty for an automatic name.")
            .setView(wrap)
            .setPositiveButton("Rename") { _, _ -> onName(field.text.toString()) }
            .setNegativeButton("Cancel", null)
            .create()
        dialog.window?.setSoftInputMode(WindowManager.LayoutParams.SOFT_INPUT_STATE_VISIBLE)
        dialog.show()
        TerminalTheme.styleDialog(activity, dialog)
        field.requestFocus()
    }
}
