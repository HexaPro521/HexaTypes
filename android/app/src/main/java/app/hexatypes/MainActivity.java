package app.hexatypes;

import android.app.Activity;
import android.content.ClipData;
import android.content.ClipboardManager;
import android.content.ContentResolver;
import android.content.Intent;
import android.database.Cursor;
import android.graphics.Color;
import android.graphics.Insets;
import android.net.Uri;
import android.os.Build;
import android.os.Bundle;
import android.provider.DocumentsContract;
import android.provider.DocumentsContract.Document;
import android.provider.OpenableColumns;
import android.util.Base64;
import android.view.View;
import android.view.WindowInsets;
import android.webkit.JavascriptInterface;
import android.webkit.RenderProcessGoneDetail;
import android.webkit.WebResourceRequest;
import android.webkit.WebResourceResponse;
import android.webkit.WebView;
import android.webkit.WebViewClient;
import android.widget.FrameLayout;
import java.io.ByteArrayInputStream;
import java.io.ByteArrayOutputStream;
import java.io.IOException;
import java.io.InputStream;
import java.io.OutputStream;
import java.util.ArrayDeque;
import java.util.HashMap;
import java.util.Map;
import java.util.Set;
import java.util.concurrent.ExecutorService;
import java.util.concurrent.Executors;
import org.json.JSONArray;
import org.json.JSONObject;

/** Shows the editor, which is packed into the app, and gives it access to files the user picks. */
public class MainActivity extends Activity {
    /** Reserved for content inside apps; never reaches the network. */
    private static final String HOST = "appassets.androidplatform.net";
    private static final Set<String> SKIP = Set.of(".git", "node_modules", "target");
    private static final int KEEP =
            Intent.FLAG_GRANT_READ_URI_PERMISSION | Intent.FLAG_GRANT_WRITE_URI_PERMISSION;

    private final ExecutorService work = Executors.newFixedThreadPool(3);
    /** File content on its way from the page, by transfer number. */
    private final Map<Integer, ByteArrayOutputStream> transfers = new HashMap<>();
    private FrameLayout root;
    private WebView web;
    private boolean ready;
    private Intent pending;
    /** The call each file dialog belongs to. */
    private final Map<Integer, String> dialogs = new HashMap<>();

    @Override
    protected void onCreate(Bundle state) {
        super.onCreate(state);
        WebView.setWebContentsDebuggingEnabled(BuildConfig.DEBUG);
        root = new FrameLayout(this);
        // Keep clear of system bars, camera cut-outs and the keyboard.
        root.setOnApplyWindowInsetsListener((v, insets) -> {
            if (Build.VERSION.SDK_INT >= 30) {
                Insets i = insets.getInsets(WindowInsets.Type.systemBars()
                        | WindowInsets.Type.displayCutout() | WindowInsets.Type.ime());
                v.setPadding(i.left, i.top, i.right, i.bottom);
                return WindowInsets.CONSUMED;
            }
            return v.onApplyWindowInsets(insets);
        });
        root.setFitsSystemWindows(Build.VERSION.SDK_INT < 30);
        setContentView(root);
        if (Build.VERSION.SDK_INT >= 33) {
            getOnBackInvokedDispatcher().registerOnBackInvokedCallback(0, this::back);
        }
        // Only a real launch opens the file again, not a restored one.
        if (state == null) pending = getIntent();
        load();
    }

    private void load() {
        ready = false;
        web = new WebView(this);
        web.getSettings().setJavaScriptEnabled(true);
        web.getSettings().setDomStorageEnabled(true);
        web.getSettings().setAllowFileAccess(false);
        web.getSettings().setAllowContentAccess(false);
        web.getSettings().setTextZoom(100);
        web.setOverScrollMode(View.OVER_SCROLL_NEVER);
        web.addJavascriptInterface(new Bridge(), "Droid");
        web.setWebViewClient(new Client());
        root.removeAllViews();
        root.addView(web);
        web.requestFocus();
        web.loadUrl("https://" + HOST + "/index.html");
    }

    @Override
    protected void onNewIntent(Intent intent) {
        super.onNewIntent(intent);
        pending = intent;
        openPending();
    }

    /** Hands a file another app sent us to the editor, once that is running. */
    private void openPending() {
        if (!ready || pending == null) return;
        Uri uri = pending.getData();
        int flags = pending.getFlags();
        pending = null;
        if (uri == null || !"content".equals(uri.getScheme())) return;
        keep(uri, flags);
        work.execute(() -> {
            try {
                JSONArray list = new JSONArray().put(describe(uri));
                run("host.incoming(" + list + ")");
            } catch (Exception e) {
                run("host.push({t:'failed',uid:0,text:" + JSONObject.quote(explain(e)) + "})");
            }
        });
    }

    @Override
    @SuppressWarnings("deprecation")
    public void onBackPressed() {
        back();
    }

    private void back() {
        if (ready) run("host.push({t:'back'})");
        else moveTaskToBack(true);
    }

    @Override
    protected void onDestroy() {
        web.destroy();
        work.shutdown();
        super.onDestroy();
    }

    private void run(String script) {
        runOnUiThread(() -> web.evaluateJavascript(script, null));
    }

    private void answer(int id, Object value) {
        run("host.answer(" + id + "," + (value instanceof String s ? JSONObject.quote(s) : value) + ")");
    }

    private void refuse(int id, String error) {
        run("host.answer(" + id + ",null," + JSONObject.quote(error) + ")");
    }

    private static String explain(Exception e) {
        if (e instanceof SecurityException) return "Android doesn't allow access to this file. Use Save As to keep your text.";
        if (e instanceof java.io.FileNotFoundException) return "The file no longer exists. Use Save As to keep your text.";
        return e.getMessage() == null ? e.toString() : e.getMessage();
    }

    /** Keeps access after a restart, where the other app permits it. */
    private void keep(Uri uri, int flags) {
        for (int f : new int[] {flags & KEEP, Intent.FLAG_GRANT_READ_URI_PERMISSION}) {
            try {
                getContentResolver().takePersistableUriPermission(uri, f);
                return;
            } catch (RuntimeException ignored) {
                // Try with less, or live with access until the app ends.
            }
        }
    }

    private JSONObject describe(Uri uri) throws Exception {
        String name = null;
        try (Cursor c = getContentResolver().query(uri, new String[] {OpenableColumns.DISPLAY_NAME}, null, null, null)) {
            if (c != null && c.moveToFirst()) name = c.getString(0);
        }
        if (name == null) name = uri.getLastPathSegment();
        return new JSONObject().put("u", uri.toString()).put("name", name == null ? "file" : name);
    }

    /** Time of the last change and size. */
    private JSONObject stat(Uri uri) throws Exception {
        long ms = 0;
        long size = -1;
        try (Cursor c = getContentResolver().query(uri, null, null, null, null)) {
            if (c == null || !c.moveToFirst()) throw new java.io.FileNotFoundException();
            int m = c.getColumnIndex(Document.COLUMN_LAST_MODIFIED);
            int s = c.getColumnIndex(OpenableColumns.SIZE);
            if (m >= 0 && !c.isNull(m)) ms = c.getLong(m);
            if (s >= 0 && !c.isNull(s)) size = c.getLong(s);
        }
        return new JSONObject().put("ms", ms).put("size", Math.max(size, 0));
    }

    private void write(Uri uri, byte[] data) throws IOException {
        ContentResolver r = getContentResolver();
        IOException last = null;
        // "wt" also shortens the file; some providers only know "rwt".
        for (String mode : new String[] {"wt", "rwt"}) {
            try (OutputStream out = r.openOutputStream(uri, mode)) {
                if (out == null) throw new IOException("The file can't be written.");
                out.write(data);
                return;
            } catch (IllegalArgumentException | UnsupportedOperationException e) {
                last = new IOException("The file can't be written.", e);
            }
        }
        throw last;
    }

    private JSONArray list(Uri tree, int max) throws Exception {
        JSONArray out = new JSONArray();
        ArrayDeque<String[]> todo = new ArrayDeque<>();
        todo.add(new String[] {DocumentsContract.getTreeDocumentId(tree), ""});
        String[] columns = {Document.COLUMN_DOCUMENT_ID, Document.COLUMN_DISPLAY_NAME, Document.COLUMN_MIME_TYPE};
        while (!todo.isEmpty() && out.length() < max) {
            String[] dir = todo.poll();
            Uri children = DocumentsContract.buildChildDocumentsUriUsingTree(tree, dir[0]);
            try (Cursor c = getContentResolver().query(children, columns, null, null, null)) {
                while (c != null && c.moveToNext() && out.length() < max) {
                    String name = c.getString(1);
                    boolean folder = Document.MIME_TYPE_DIR.equals(c.getString(2));
                    out.put(new JSONObject()
                            .put("p", dir[1] + name)
                            .put("d", folder)
                            .put("u", DocumentsContract.buildDocumentUriUsingTree(tree, c.getString(0)).toString()));
                    if (folder && !SKIP.contains(name)) todo.add(new String[] {c.getString(0), dir[1] + name + "/"});
                }
            }
        }
        return out;
    }

    private void dialog(int id, String what, Intent intent) {
        dialogs.put(id, what);
        try {
            startActivityForResult(intent.addFlags(KEEP | Intent.FLAG_GRANT_PERSISTABLE_URI_PERMISSION), id & 0xffff);
        } catch (android.content.ActivityNotFoundException e) {
            refuse(id, "This device has no file picker.");
        }
    }

    @Override
    protected void onActivityResult(int id, int result, Intent data) {
        super.onActivityResult(id, result, data);
        String what = dialogs.remove(id);
        if (what == null) return;
        if (result != RESULT_OK || data == null) {
            refuse(id, "cancelled");
            return;
        }
        JSONArray list = new JSONArray();
        try {
            ClipData many = data.getClipData();
            int n = many == null ? 1 : many.getItemCount();
            for (int i = 0; i < n; i++) {
                Uri uri = many == null ? data.getData() : many.getItemAt(i).getUri();
                keep(uri, KEEP);
                Uri shown = what.equals("folder")
                        ? DocumentsContract.buildDocumentUriUsingTree(uri, DocumentsContract.getTreeDocumentId(uri)) : uri;
                list.put(describe(shown).put("u", uri.toString()));
            }
            answer(id, what.equals("open") ? list : list.getJSONObject(0));
        } catch (Exception e) {
            refuse(id, explain(e));
        }
    }

    /** Called by host.js, on a thread of its own. */
    private class Bridge {
        @JavascriptInterface
        public void chunk(int transfer, String base64) {
            byte[] b = Base64.decode(base64, Base64.DEFAULT);
            synchronized (transfers) {
                transfers.computeIfAbsent(transfer, k -> new ByteArrayOutputStream()).write(b, 0, b.length);
            }
        }

        @JavascriptInterface
        public void call(int id, String what, String json) {
            runOnUiThread(() -> {
                try {
                    handle(id, what, new JSONObject(json));
                } catch (Exception e) {
                    refuse(id, explain(e));
                }
            });
        }
    }

    private interface Task {
        Object run() throws Exception;
    }

    private void background(int id, Task task) {
        work.execute(() -> {
            try {
                answer(id, task.run());
            } catch (Exception e) {
                refuse(id, explain(e));
            }
        });
    }

    private void handle(int id, String what, JSONObject a) throws Exception {
        ClipboardManager clip = getSystemService(ClipboardManager.class);
        Uri uri = a.has("u") ? Uri.parse(a.getString("u")) : null;
        switch (what) {
            case "open" -> dialog(id, what, new Intent(Intent.ACTION_OPEN_DOCUMENT)
                    .addCategory(Intent.CATEGORY_OPENABLE).setType("*/*").putExtra(Intent.EXTRA_ALLOW_MULTIPLE, true));
            // A general type keeps Android from adding ".txt" to names like "main.rs".
            case "saveAs" -> dialog(id, what, new Intent(Intent.ACTION_CREATE_DOCUMENT)
                    .addCategory(Intent.CATEGORY_OPENABLE).setType("application/octet-stream")
                    .putExtra(Intent.EXTRA_TITLE, a.getString("name")));
            case "folder" -> dialog(id, what, new Intent(Intent.ACTION_OPEN_DOCUMENT_TREE));
            case "stat" -> background(id, () -> stat(uri));
            case "list" -> background(id, () -> list(uri, a.getInt("max")));
            case "write" -> background(id, () -> {
                ByteArrayOutputStream data;
                synchronized (transfers) {
                    data = transfers.remove(a.getInt("data"));
                }
                write(uri, data == null ? new byte[0] : data.toByteArray());
                return stat(uri);
            });
            case "create" -> background(id, () -> {
                Uri parent = DocumentsContract.isDocumentUri(this, uri) ? uri
                        : DocumentsContract.buildDocumentUriUsingTree(uri, DocumentsContract.getTreeDocumentId(uri));
                String type = a.getBoolean("folder") ? Document.MIME_TYPE_DIR : "application/octet-stream";
                return describe(DocumentsContract.createDocument(getContentResolver(), parent, type, a.getString("name")));
            });
            case "copy" -> {
                clip.setPrimaryClip(ClipData.newPlainText("text", a.getString("text")));
                answer(id, "");
            }
            case "paste" -> {
                ClipData c = clip.getPrimaryClip();
                CharSequence t = c == null || c.getItemCount() == 0 ? "" : c.getItemAt(0).coerceToText(this);
                answer(id, String.valueOf(t));
            }
            case "leave" -> moveTaskToBack(true);
            case "dark" -> {
                boolean on = a.getBoolean("on");
                root.setBackgroundColor(Color.parseColor(on ? "#23272E" : "#F2F4F6"));
                int light = View.SYSTEM_UI_FLAG_LIGHT_STATUS_BAR | View.SYSTEM_UI_FLAG_LIGHT_NAVIGATION_BAR;
                getWindow().getDecorView().setSystemUiVisibility(on ? 0 : light);
                // The editor draws, so it is ready for files.
                ready = true;
                openPending();
                answer(id, "");
            }
            default -> refuse(id, "Unknown request " + what);
        }
    }

    private class Client extends WebViewClient {
        @Override
        public boolean shouldOverrideUrlLoading(WebView v, WebResourceRequest r) {
            return !HOST.equals(r.getUrl().getHost());
        }

        @Override
        public boolean onRenderProcessGone(WebView v, RenderProcessGoneDetail d) {
            // The text is stored, so just start the page again.
            load();
            v.destroy();
            return true;
        }

        @Override
        public WebResourceResponse shouldInterceptRequest(WebView v, WebResourceRequest r) {
            Uri url = r.getUrl();
            if (!HOST.equals(url.getHost())) return reply(403, "text/plain", new ByteArrayInputStream(new byte[0]));
            String path = url.getPath();
            try {
                if ("/file".equals(path)) {
                    Uri file = Uri.parse(url.getQueryParameter("u"));
                    if (!"content".equals(file.getScheme())) throw new IOException();
                    InputStream in = getContentResolver().openInputStream(file);
                    if (in == null) throw new IOException();
                    return reply(200, "application/octet-stream", in);
                }
                String type = path.endsWith(".html") ? "text/html" : path.endsWith(".js") ? "text/javascript"
                        : path.endsWith(".wasm") ? "application/wasm" : path.endsWith(".svg") ? "image/svg+xml"
                        : "application/json";
                return reply(200, type, getAssets().open("web" + path));
            } catch (IOException | RuntimeException e) {
                return reply(404, "text/plain", new ByteArrayInputStream(new byte[0]));
            }
        }

        private WebResourceResponse reply(int code, String type, InputStream in) {
            String charset = type.startsWith("text/") ? "utf-8" : null;
            return new WebResourceResponse(type, charset, code, code == 200 ? "OK" : "Error",
                    Map.of("Cache-Control", "no-store"), in);
        }
    }
}
