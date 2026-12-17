package com.conime.ime

import android.app.Activity
import android.os.Bundle
import android.view.WindowManager
import android.widget.EditText

/** Debug-only text field host for manual IME verification and screenshots. */
class InputTestActivity : Activity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        window.setSoftInputMode(
            WindowManager.LayoutParams.SOFT_INPUT_STATE_ALWAYS_VISIBLE or
                WindowManager.LayoutParams.SOFT_INPUT_ADJUST_RESIZE
        )
        val edit = EditText(this).apply {
            id = android.R.id.edit
            hint = "conime test"
            setTextSize(20f)
            isFocusableInTouchMode = true
            setPadding(24, 24, 24, 24)
        }
        setContentView(edit)
        edit.requestFocus()
    }
}
