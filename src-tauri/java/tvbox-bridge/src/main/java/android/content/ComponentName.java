package android.content;

public class ComponentName {
    private String pkg;
    private String cls;

    public ComponentName(String pkg, String cls) {
        this.pkg = pkg;
        this.cls = cls;
    }

    public ComponentName(Context ctx, String cls) {
        this.pkg = ctx.getPackageName();
        this.cls = cls;
    }

    public String getPackageName() { return pkg; }
    public String getClassName() { return cls; }
    public String flattenToString() { return pkg + "/" + cls; }

    @Override
    public String toString() { return "ComponentInfo{" + pkg + "/" + cls + "}"; }
}
