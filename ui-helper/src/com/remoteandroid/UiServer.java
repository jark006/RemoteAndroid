package com.remoteandroid;

import android.graphics.Bitmap;
import android.graphics.Rect;
import android.os.Bundle;
import android.os.Looper;
import android.os.SystemClock;
import android.view.InputDevice;
import android.view.KeyEvent;
import android.view.MotionEvent;
import android.view.accessibility.AccessibilityNodeInfo;

import java.io.BufferedReader;
import java.io.BufferedWriter;
import java.io.File;
import java.io.FileOutputStream;
import java.io.FileWriter;
import java.io.InputStreamReader;
import java.io.OutputStreamWriter;
import java.lang.reflect.Constructor;
import java.lang.reflect.Method;
import java.net.InetAddress;
import java.net.InetSocketAddress;
import java.net.ServerSocket;
import java.net.Socket;
import java.nio.charset.StandardCharsets;
import java.util.Base64;

/**
 * Persistent UiAutomation sidecar for RemoteAndroid.
 *
 * Started by the Rust agent as:
 *   app_process -Djava.class.path=/data/local/tmp/remote-android-ui.jar /system/bin \
 *       com.remoteandroid.UiServer <auth-token>
 *
 * It talks a small line protocol on 127.0.0.1:18023 and requires the token as
 * the first line of every connection.  The sidecar avoids the slow legacy
 * uiautomator process startup and its wait-for-idle behaviour, and provides
 * Unicode text injection through AccessibilityNodeInfo.ACTION_SET_TEXT.
 */
public final class UiServer {
    private static final int PORT = 18023;
    private static final String LOG_PATH = "/data/local/tmp/remote-android-ui.log";
    private static final int MAX_NODES = 6000;

    private final Object automation;
    private final Method connect;
    private final Method disconnect;
    private final Method getRoot;
    private final Method injectInputEvent;
    private final Method takeScreenshot;
    private final Object lock = new Object();

    private UiServer() throws Exception {
        Class<?> automationClass = Class.forName("android.app.UiAutomation");
        Class<?> connectionClass = Class.forName("android.app.UiAutomationConnection");
        Class<?> connectionInterface = Class.forName("android.app.IUiAutomationConnection");
        Constructor<?> constructor = automationClass.getConstructor(Looper.class, connectionInterface);
        automation = constructor.newInstance(Looper.getMainLooper(), connectionClass.getConstructor().newInstance());
        connect = automationClass.getMethod("connect", int.class);
        disconnect = automationClass.getMethod("disconnect");
        getRoot = automationClass.getMethod("getRootInActiveWindow");
        injectInputEvent = automationClass.getMethod("injectInputEvent", android.view.InputEvent.class, boolean.class);
        Method screenshot = null;
        try {
            screenshot = automationClass.getMethod("takeScreenshot");
        } catch (Throwable ignored) {
        }
        takeScreenshot = screenshot;
    }

    private void connect() throws Exception {
        connect.invoke(automation, 1);
        for (int attempt = 0; attempt < 30; attempt++) {
            if (root() != null) {
                return;
            }
            Thread.sleep(100);
        }
    }

    private AccessibilityNodeInfo root() {
        try {
            return (AccessibilityNodeInfo) getRoot.invoke(automation);
        } catch (Throwable error) {
            return null;
        }
    }

    private boolean inject(android.view.InputEvent event) {
        try {
            return Boolean.TRUE.equals(injectInputEvent.invoke(automation, event, true));
        } catch (Throwable error) {
            log("inject failed: " + error);
            return false;
        } finally {
            if (event instanceof MotionEvent) {
                ((MotionEvent) event).recycle();
            }
        }
    }

    private void tap(int x, int y) {
        long down = SystemClock.uptimeMillis();
        inject(motion(down, down, MotionEvent.ACTION_DOWN, x, y));
        inject(motion(down, down + 40, MotionEvent.ACTION_UP, x, y));
    }

    private void longPress(int x, int y, int durationMs) {
        long down = SystemClock.uptimeMillis();
        inject(motion(down, down, MotionEvent.ACTION_DOWN, x, y));
        sleep(durationMs);
        inject(motion(down, down + durationMs, MotionEvent.ACTION_UP, x, y));
    }

    private void swipe(int x1, int y1, int x2, int y2, int durationMs) {
        int duration = Math.max(50, Math.min(20000, durationMs));
        int steps = Math.max(8, Math.min(80, duration / 10));
        long down = SystemClock.uptimeMillis();
        inject(motion(down, down, MotionEvent.ACTION_DOWN, x1, y1));
        for (int index = 1; index <= steps; index++) {
            float fraction = (float) index / steps;
            int x = Math.round(x1 + (x2 - x1) * fraction);
            int y = Math.round(y1 + (y2 - y1) * fraction);
            inject(motion(down, down + (long) (duration * fraction), MotionEvent.ACTION_MOVE, x, y));
            sleep(Math.max(1, duration / steps));
        }
        inject(motion(down, down + duration, MotionEvent.ACTION_UP, x2, y2));
    }

    private MotionEvent motion(long down, long when, int action, int x, int y) {
        MotionEvent event = MotionEvent.obtain(down, when, action, x, y, 0);
        event.setSource(InputDevice.SOURCE_TOUCHSCREEN);
        return event;
    }

    private void key(int code) {
        long now = SystemClock.uptimeMillis();
        android.view.KeyEvent down = new KeyEvent(now, now, KeyEvent.ACTION_DOWN, code, 0);
        android.view.KeyEvent up = new KeyEvent(now, now + 30, KeyEvent.ACTION_UP, code, 0);
        down.setSource(InputDevice.SOURCE_KEYBOARD);
        up.setSource(InputDevice.SOURCE_KEYBOARD);
        try {
            injectInputEvent.invoke(automation, down, true);
            injectInputEvent.invoke(automation, up, true);
        } catch (Throwable error) {
            log("key inject failed: " + error);
        }
    }

    private String dump(String path) throws Exception {
        AccessibilityNodeInfo root = root();
        StringBuilder xml = new StringBuilder(131072);
        xml.append("<?xml version='1.0' encoding='UTF-8' standalone='yes' ?><hierarchy rotation=\"0\">");
        int[] count = new int[] {0};
        if (root != null) {
            appendNode(xml, root, 0, 0, count);
        }
        xml.append("</hierarchy>");
        try (BufferedWriter writer = new BufferedWriter(
                new OutputStreamWriter(new FileOutputStream(path), StandardCharsets.UTF_8))) {
            writer.write(xml.toString());
        }
        return "OK " + new File(path).length() + " " + count[0];
    }

    private void appendNode(StringBuilder xml, AccessibilityNodeInfo node, int index, int depth, int[] count) {
        if (count[0] >= MAX_NODES) {
            return;
        }
        count[0]++;
        Rect bounds = new Rect();
        node.getBoundsInScreen(bounds);
        xml.append("<node");
        attribute(xml, "index", Integer.toString(index));
        attribute(xml, "text", safe(node.getText()));
        attribute(xml, "resource-id", safe(node.getViewIdResourceName()));
        attribute(xml, "class", safe(node.getClassName()));
        attribute(xml, "package", safe(node.getPackageName()));
        attribute(xml, "content-desc", safe(node.getContentDescription()));
        attribute(xml, "checkable", Boolean.toString(node.isCheckable()));
        attribute(xml, "checked", Boolean.toString(node.isChecked()));
        attribute(xml, "clickable", Boolean.toString(node.isClickable()));
        attribute(xml, "enabled", Boolean.toString(node.isEnabled()));
        attribute(xml, "focusable", Boolean.toString(node.isFocusable()));
        attribute(xml, "focused", Boolean.toString(node.isFocused()));
        attribute(xml, "scrollable", Boolean.toString(node.isScrollable()));
        attribute(xml, "long-clickable", Boolean.toString(node.isLongClickable()));
        attribute(xml, "password", Boolean.toString(node.isPassword()));
        attribute(xml, "selected", Boolean.toString(node.isSelected()));
        attribute(xml, "editable", Boolean.toString(node.isEditable()));
        attribute(xml, "depth", Integer.toString(depth));
        attribute(xml, "bounds", "[" + bounds.left + "," + bounds.top + "][" + bounds.right + "," + bounds.bottom + "]");
        xml.append('>');
        int children = node.getChildCount();
        for (int child = 0; child < children; child++) {
            AccessibilityNodeInfo info = node.getChild(child);
            if (info == null) {
                continue;
            }
            appendNode(xml, info, child, depth + 1, count);
        }
        xml.append("</node>");
    }

    private static String safe(CharSequence value) {
        return value == null ? "" : value.toString();
    }

    private static void attribute(StringBuilder xml, String name, String value) {
        xml.append(' ').append(name).append("=\"");
        for (int index = 0; index < value.length(); index++) {
            char character = value.charAt(index);
            switch (character) {
                case '&':
                    xml.append("&amp;");
                    break;
                case '<':
                    xml.append("&lt;");
                    break;
                case '>':
                    xml.append("&gt;");
                    break;
                case '"':
                    xml.append("&quot;");
                    break;
                case '\'':
                    xml.append("&apos;");
                    break;
                case '\n':
                    xml.append("&#10;");
                    break;
                case '\r':
                    xml.append("&#13;");
                    break;
                case '\t':
                    xml.append("&#9;");
                    break;
                default:
                    if (character < 0x20) {
                        xml.append(' ');
                    } else {
                        xml.append(character);
                    }
            }
        }
        xml.append('"');
    }

    private String setText(String text, String rid, String exact) {
        AccessibilityNodeInfo root = root();
        if (root == null) {
            return "ERR no active window";
        }
        AccessibilityNodeInfo target = findTextTarget(root, text, rid, exact, 0);
        if (target == null) {
            return "ERR no editable target";
        }
        if (!target.isFocused()) {
            target.performAction(AccessibilityNodeInfo.ACTION_FOCUS);
        }
        Bundle arguments = new Bundle();
        arguments.putCharSequence(
                AccessibilityNodeInfo.ACTION_ARGUMENT_SET_TEXT_CHARSEQUENCE, text);
        boolean ok = target.performAction(AccessibilityNodeInfo.ACTION_SET_TEXT, arguments);
        return ok ? "OK" : "ERR ACTION_SET_TEXT rejected";
    }

    private AccessibilityNodeInfo findTextTarget(
            AccessibilityNodeInfo node, String text, String rid, String exact, int depth) {
        if (depth > 60) {
            return null;
        }
        String nodeRid = node.getViewIdResourceName();
        String nodeText = safe(node.getText());
        boolean editable = node.isEditable()
                || safe(node.getClassName()).contains("EditText");
        if (rid != null && !rid.isEmpty() && rid.equals(nodeRid) && editable) {
            return node;
        }
        if (exact != null && !exact.isEmpty() && exact.equals(nodeText) && editable) {
            return node;
        }
        if (editable && node.isFocused()) {
            return node;
        }
        int children = node.getChildCount();
        for (int index = 0; index < children; index++) {
            AccessibilityNodeInfo child = node.getChild(index);
            if (child == null) {
                continue;
            }
            AccessibilityNodeInfo found = findTextTarget(child, text, rid, exact, depth + 1);
            if (found != null) {
                return found;
            }
        }
        return null;
    }

    private String screenshot(String path) throws Exception {
        if (takeScreenshot == null) {
            return "ERR takeScreenshot unavailable (Android < 11)";
        }
        Object value = takeScreenshot.invoke(automation);
        if (!(value instanceof Bitmap)) {
            return "ERR takeScreenshot returned null";
        }
        Bitmap bitmap = (Bitmap) value;
        try (FileOutputStream stream = new FileOutputStream(path)) {
            bitmap.compress(Bitmap.CompressFormat.PNG, 100, stream);
        } finally {
            bitmap.recycle();
        }
        return "OK " + new File(path).length();
    }

    private String execute(String line) throws Exception {
        String[] parts = line.split(" ");
        String command = parts[0];
        switch (command) {
            case "ping":
                return "OK pong";
            case "dump":
                require(parts.length >= 2, "dump requires a path");
                return dump(decode(parts[1]));
            case "shot":
                require(parts.length >= 2, "shot requires a path");
                return screenshot(decode(parts[1]));
            case "click":
                require(parts.length >= 3, "click requires x y");
                tap(intArg(parts[1]), intArg(parts[2]));
                return "OK";
            case "swipe":
                require(parts.length >= 6, "swipe requires x1 y1 x2 y2 ms");
                swipe(intArg(parts[1]), intArg(parts[2]), intArg(parts[3]), intArg(parts[4]), intArg(parts[5]));
                return "OK";
            case "longpress":
                require(parts.length >= 4, "longpress requires x y ms");
                longPress(intArg(parts[1]), intArg(parts[2]), intArg(parts[3]));
                return "OK";
            case "key":
                require(parts.length >= 2, "key requires a code");
                key(intArg(parts[1]));
                return "OK";
            case "settext":
                require(parts.length >= 2, "settext requires base64 text");
                return setText(decode(parts[1]),
                        parts.length >= 3 ? decode(parts[2]) : null,
                        parts.length >= 4 ? decode(parts[3]) : null);
            case "package":
                AccessibilityNodeInfo root = root();
                return "OK " + (root == null ? "" : safe(root.getPackageName()));
            case "size": {
                android.util.DisplayMetrics metrics = android.content.res.Resources.getSystem().getDisplayMetrics();
                return "OK " + metrics.widthPixels + "x" + metrics.heightPixels;
            }
            case "bye":
                return "OK bye";
            default:
                return "ERR unknown command " + command;
        }
    }

    private static String decode(String value) {
        return new String(Base64.getDecoder().decode(value), StandardCharsets.UTF_8);
    }

    private static int intArg(String value) {
        return Integer.parseInt(value.trim());
    }

    private static void require(boolean condition, String message) {
        if (!condition) {
            throw new IllegalArgumentException(message);
        }
    }

    private static void sleep(long milliseconds) {
        try {
            Thread.sleep(milliseconds);
        } catch (InterruptedException ignored) {
            Thread.currentThread().interrupt();
        }
    }

    private static void log(String message) {
        try (FileWriter writer = new FileWriter(LOG_PATH, true)) {
            writer.write(message + "\n");
        } catch (Throwable ignored) {
        }
    }

    private void handle(Socket socket, String token) {
        try {
            socket.setTcpNoDelay(true);
            BufferedReader input = new BufferedReader(
                    new InputStreamReader(socket.getInputStream(), StandardCharsets.UTF_8));
            BufferedWriter output = new BufferedWriter(
                    new OutputStreamWriter(socket.getOutputStream(), StandardCharsets.UTF_8));
            String auth = input.readLine();
            if (auth == null || !auth.equals("AUTH " + token)) {
                output.write("ERR auth\n");
                output.flush();
                return;
            }
            output.write("OK authenticated\n");
            output.flush();
            String line;
            while ((line = input.readLine()) != null) {
                line = line.trim();
                if (line.isEmpty()) {
                    continue;
                }
                String response;
                try {
                    synchronized (lock) {
                        response = execute(line);
                    }
                } catch (Throwable error) {
                    response = "ERR " + oneLine(error.toString());
                }
                output.write(response);
                output.write('\n');
                output.flush();
                if (line.equals("bye")) {
                    break;
                }
            }
        } catch (Throwable error) {
            log("connection error: " + error);
        } finally {
            try {
                socket.close();
            } catch (Throwable ignored) {
            }
        }
    }

    private static String oneLine(String value) {
        return value == null ? "unknown" : value.replace('\n', ' ').replace('\r', ' ');
    }

    public static void main(String[] args) {
        if (args.length < 1 || args[0].isEmpty()) {
            System.err.println("usage: UiServer <auth-token>");
            System.exit(2);
        }
        try {
            Looper.prepareMainLooper();
            UiServer server = new UiServer();
            server.connect();
            ServerSocket listener = new ServerSocket();
            listener.setReuseAddress(true);
            listener.bind(new InetSocketAddress(InetAddress.getByName("127.0.0.1"), PORT));
            log("ui server listening on 127.0.0.1:" + PORT + " android=" + android.os.Build.VERSION.SDK_INT);
            while (true) {
                Socket socket = listener.accept();
                UiServer self = server;
                String token = args[0];
                Thread thread = new Thread(() -> self.handle(socket, token), "remoteandroid-ui-client");
                thread.setDaemon(true);
                thread.start();
            }
        } catch (Throwable error) {
            log("fatal: " + error);
            error.printStackTrace();
            System.exit(1);
        }
    }
}
