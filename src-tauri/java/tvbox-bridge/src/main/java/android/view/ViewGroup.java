package android.view;

import android.content.Context;

public class ViewGroup extends View {
    public ViewGroup(Context context) { super(context); }

    public void addView(View child) {}
    public void removeView(View child) {}
    public void removeAllViews() {}
    public int getChildCount() { return 0; }
    public View getChildAt(int index) { return null; }

    public static class LayoutParams {
        public static final int MATCH_PARENT = -1;
        public static final int WRAP_CONTENT = -2;
        public int width;
        public int height;
        public LayoutParams(int width, int height) {
            this.width = width;
            this.height = height;
        }
    }

    public static class MarginLayoutParams extends LayoutParams {
        public int leftMargin, topMargin, rightMargin, bottomMargin;
        public MarginLayoutParams(int width, int height) { super(width, height); }
    }
}
