package android.widget;

import android.content.Context;
import android.text.Editable;
import android.view.View;

public class EditText extends View {
    private String text = "";

    public EditText(Context context) { super(context); }

    public Editable getText() { return new Editable(text); }
    public void setText(CharSequence text) { this.text = text != null ? text.toString() : ""; }
    public void setHint(CharSequence hint) {}
}
