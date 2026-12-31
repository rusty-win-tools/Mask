using System.Runtime.InteropServices;
using Microsoft.UI.Xaml.Controls;
using Windows.System;

namespace RustyPreview;

public sealed partial class MainWindow
{
    private const int CaptureId = 0x524d;
    private const uint CaptureKey = (uint)VirtualKey.R;
    private delegate nint Subclass(nint hwnd, uint message, nuint wparam, nint lparam, nuint id, nuint data);
    private Subclass? captureProc;
    private bool captureEnabled;

    [DllImport("user32.dll")]
    private static extern bool RegisterHotKey(nint hwnd, int id, uint modifiers, uint key);
    [DllImport("user32.dll")]
    private static extern bool UnregisterHotKey(nint hwnd, int id);
    [DllImport("comctl32.dll")]
    private static extern bool SetWindowSubclass(nint hwnd, Subclass callback, nuint id, nuint data);
    [DllImport("comctl32.dll")]
    private static extern bool RemoveWindowSubclass(nint hwnd, Subclass callback, nuint id);
    [DllImport("comctl32.dll")]
    private static extern nint DefSubclassProc(nint hwnd, uint message, nuint wparam, nint lparam);

    private ToggleSwitch CaptureToggle()
    {
        var toggle = new ToggleSwitch { Header = "Capture from other apps · Ctrl+Alt+R", OnContent = "On for this session", OffContent = "Off" };
        toggle.Toggled += (_, _) =>
        {
            if (!toggle.IsOn) { UnregisterCapture(); return; }
            // Root the native callback until the subclass has been removed.
            captureProc ??= CaptureMessage;
            captureEnabled = SetWindowSubclass(Hwnd, captureProc, CaptureId, 0) &&
                RegisterHotKey(Hwnd, CaptureId, 0x4003 /* Ctrl + Alt, no repeat */, CaptureKey);
            if (!captureEnabled)
            {
                toggle.IsOn = false;
                Notify("Ctrl+Alt+R is unavailable. Use F8 in Mask or Select region.", InfoBarSeverity.Warning);
            }
        };
        return toggle;
    }

    private nint CaptureMessage(nint hwnd, uint message, nuint wparam, nint lparam, nuint id, nuint data)
    {
        if (message != 0x0312 /* WM_HOTKEY */ || wparam != CaptureId || !captureEnabled)
            return DefSubclassProc(hwnd, message, wparam, lparam);
        DispatcherQueue.TryEnqueue(async () =>
        {
            if (!captureEnabled || busy || drag != null || hostDialog || hostClosing || hostCheckingClose) return;
            if (dirty) Activate();
            await GuardAsync(() => RunAsync(() => LoadAsync("region")));
        });
        return 0;
    }

    private void UnregisterCapture()
    {
        if (captureEnabled) UnregisterHotKey(Hwnd, CaptureId);
        captureEnabled = false;
        if (captureProc != null && RemoveWindowSubclass(Hwnd, captureProc, CaptureId)) captureProc = null;
    }

    partial void OnPreviewClosed() => UnregisterCapture();
}
