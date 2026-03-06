package android.text;

public class Editable implements CharSequence {
    private String text;

    public Editable(String text) { this.text = text != null ? text : ""; }

    @Override public int length() { return text.length(); }
    @Override public char charAt(int index) { return text.charAt(index); }
    @Override public CharSequence subSequence(int start, int end) { return text.subSequence(start, end); }
    @Override public String toString() { return text; }

    public Editable append(CharSequence csq) { text += csq; return this; }
    public Editable replace(int st, int en, CharSequence text) {
        this.text = this.text.substring(0, st) + text + this.text.substring(en);
        return this;
    }
    public Editable clear() { text = ""; return this; }
}
