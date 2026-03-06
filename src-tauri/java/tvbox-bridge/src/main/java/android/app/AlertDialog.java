package android.app;

import android.content.Context;
import android.content.DialogInterface;

public class AlertDialog implements DialogInterface {
    public void show() {}
    public void dismiss() {}
    public void cancel() {}

    public static class Builder {
        public Builder(Context context) {}
        public Builder setTitle(CharSequence title) { return this; }
        public Builder setMessage(CharSequence message) { return this; }
        public Builder setPositiveButton(CharSequence text, OnClickListener listener) { return this; }
        public Builder setNegativeButton(CharSequence text, OnClickListener listener) { return this; }
        public Builder setNeutralButton(CharSequence text, OnClickListener listener) { return this; }
        public Builder setView(android.view.View view) { return this; }
        public Builder setCancelable(boolean cancelable) { return this; }
        public Builder setOnCancelListener(OnCancelListener listener) { return this; }
        public Builder setOnShowListener(OnShowListener listener) { return this; }
        public AlertDialog create() { return new AlertDialog(); }
        public AlertDialog show() { return new AlertDialog(); }
    }
}
