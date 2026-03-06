package android.view;

import android.content.Context;

public class View {
    public static final int VISIBLE = 0;
    public static final int INVISIBLE = 4;
    public static final int GONE = 8;

    protected Context context;

    public View(Context context) { this.context = context; }

    public Context getContext() { return context; }
    public void setVisibility(int visibility) {}
    public int getVisibility() { return VISIBLE; }
    public void setOnClickListener(OnClickListener l) {}
    public void setTag(Object tag) {}
    public Object getTag() { return null; }
    public void requestFocus() {}

    public interface OnClickListener {
        void onClick(View v);
    }

    public static class MeasureSpec {
        public static final int UNSPECIFIED = 0;
        public static final int EXACTLY = 1;
        public static final int AT_MOST = 2;
    }
}
