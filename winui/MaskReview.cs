using Microsoft.UI.Input;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Input;
using Microsoft.UI.Xaml.Media;
using Windows.ApplicationModel.DataTransfer;
using Windows.Foundation;
using Windows.Storage;
using Windows.System;
using Windows.UI.Core;

namespace RustyPreview;

public sealed partial class MainWindow
{
    private sealed record Pan(uint Pointer, Point Origin, double X, double Y);
    private Pan? pan;
    private readonly Grid proofSheet = new();
    private readonly Image sourceTile = Tile();
    private readonly Image proofTile = Tile();
    private readonly TextBox saveName = new() { Text = "Redacted", MinWidth = 0, MaxLength = 80 };
    private int sourceVersion, proofVersion;

    private static Image Tile() => new()
    {
        Stretch = Stretch.Fill, IsHitTestVisible = false, HorizontalAlignment = HorizontalAlignment.Left,
        VerticalAlignment = VerticalAlignment.Top
    };

    private void ConnectMaskInput()
    {
        Root.PreviewKeyDown += MaskKeys;
        WireView(view, layer);
        Activated += (_, e) =>
        {
            if (e.WindowActivationState == WindowActivationState.Deactivated && (drag != null || pan != null)) CancelDrag();
        };
        layer.RightTapped += (_, args) =>
        {
            if (busy || revealing || drag != null || width == 0) return;
            var p = args.GetPosition(layer);
            double x = p.X * width / sheet.Width, y = p.Y * height / sheet.Height;
            int index = Array.FindLastIndex(boxes, b => x >= b.Left && x < b.Right && y >= b.Top && y < b.Bottom);
            if (index < 0) return;
            masks.SelectedIndex = index;
            MaskMenu(index).ShowAt(layer, p);
            args.Handled = true;
        };
        PageSurface.AllowDrop = true;
        PageSurface.DragOver += (_, e) =>
        {
            e.AcceptedOperation = !busy && drag == null && pan == null && e.DataView.Contains(StandardDataFormats.StorageItems)
                ? DataPackageOperation.Copy : DataPackageOperation.None;
            e.Handled = true;
        };
        PageSurface.Drop += async (_, e) =>
        {
            e.Handled = true;
            if (busy || drag != null || pan != null || !e.DataView.Contains(StandardDataFormats.StorageItems)) return;
            var deferral = e.GetDeferral();
            try
            {
                await GuardAsync(() => RunAsync(async () =>
                {
                    var items = await e.DataView.GetStorageItemsAsync();
                    if (items.Count != 1 || items[0] is not StorageFile file)
                        throw new InvalidOperationException("Drop one PNG, JPEG, BMP or WebP file.");
                    await LoadAsync("open", [file.Path]);
                }));
            }
            finally { deferral.Complete(); }
        };
    }

    private MenuFlyout MaskMenu(int index)
    {
        var menu = new MenuFlyout();
        void Add(string text, object action)
        {
            var item = new MenuFlyoutItem { Text = text };
            item.Click += async (_, _) => await GuardAsync(() => RunAsync(() => EditAsync(action)));
            menu.Items.Add(item);
        }
        Add(boxes[index].Enabled ? "Exclude from output" : "Enable mask", new { op = "toggle", index });
        Add("Grow by 2 pixels", new { op = "adjust", index, grow = true });
        Add("Shrink by 2 pixels", new { op = "adjust", index, grow = false });
        menu.Items.Add(new MenuFlyoutSeparator());
        Add("Remove mask", new { op = "remove", index });
        return menu;
    }

    private static bool Down(VirtualKey key) =>
        (InputKeyboardSource.GetKeyStateForCurrentThread(key) & CoreVirtualKeyStates.Down) != 0;

    private async void MaskKeys(object sender, KeyRoutedEventArgs args)
    {
        if (hostDialog || hostClosing || hostCheckingClose || busy || Down(VirtualKey.Menu)) return;
        if (drag != null || pan != null)
        {
            if (args.Key == VirtualKey.Escape) { CancelDrag(); args.Handled = true; }
            return;
        }
        bool ctrl = Down(VirtualKey.Control), shift = Down(VirtualKey.Shift);
        Func<Task>? action = null;
        if (!ctrl && !shift && args.Key == VirtualKey.F8) action = () => LoadAsync("region");
        else if (ctrl && !shift && args.Key == VirtualKey.O) action = () => LoadAsync("open");
        else if (ctrl && (shift && args.Key == VirtualKey.C || !shift && args.Key == VirtualKey.S))
        {
            args.Handled = true;
            if (active == 0) { Notify("Add or enable a mask before exporting."); return; }
            if (!outputVisible || token == null) { GoTo(1); return; }
            if (reviewed.IsChecked != true)
            {
                reviewed.Focus(FocusState.Keyboard);
                Notify("Review the entire output, then check the review box.");
                return;
            }
            action = () => ExportAsync(shift);
        }
        else if (FocusManager.GetFocusedElement(Root.XamlRoot) is TextBox or NumberBox) return;
        else if (ctrl && !shift && args.Key == VirtualKey.V) action = () => LoadAsync("paste");
        else if (hostIndex == 0 && ctrl && !shift && args.Key == VirtualKey.Z && undo.IsEnabled)
            action = () => EditAsync(new { op = "undo" });
        else if (hostIndex == 0 && ctrl && !shift && args.Key == VirtualKey.Y && redo.IsEnabled)
            action = () => EditAsync(new { op = "redo" });
        else if (hostIndex == 0 && !ctrl && selected >= 0)
        {
            int step = shift ? 10 : 1;
            var (dx, dy) = args.Key switch
            {
                VirtualKey.Left => (-step, 0), VirtualKey.Right => (step, 0),
                VirtualKey.Up => (0, -step), VirtualKey.Down => (0, step), _ => (0, 0)
            };
            if (dx != 0 || dy != 0) action = () => EditAsync(new { op = "move", index = selected, dx, dy });
            else if (!shift && args.Key == VirtualKey.Delete)
                action = () => EditAsync(new { op = "remove", index = selected });
        }
        if (action == null) return;
        args.Handled = true;
        await GuardAsync(() => RunAsync(action));
    }

    private void CenterSelected(float? factor = null)
    {
        if (selected < 0 || selected >= boxes.Length || !double.IsFinite(sheet.Width)) return;
        var box = boxes[selected];
        var zoom = factor ?? view.ZoomFactor;
        double x = (box.Left + box.Right) * .5 * sheet.Width * zoom / width;
        double y = (box.Top + box.Bottom) * .5 * sheet.Height * zoom / height;
        view.ChangeView(Math.Max(0, x - view.ViewportWidth / 2), Math.Max(0, y - view.ViewportHeight / 2), zoom, true);
    }

    private void WireView(ScrollViewer viewer, FrameworkElement surface)
    {
        bool proof = viewer == resultView;
        viewer.ViewChanged += (_, e) =>
        {
            if (!proof && drag == null && !e.IsIntermediate) DrawOverlay();
            QueueDetail(proof);
        };
        surface.PointerPressed += (_, args) =>
        {
            if (busy || revealing || drag != null || pan != null || width == 0) return;
            var point = args.GetCurrentPoint(viewer);
            if (!point.Properties.IsMiddleButtonPressed && !(point.Properties.IsLeftButtonPressed && (proof || Down(VirtualKey.Space)))) return;
            if (!surface.CapturePointer(args.Pointer)) return;
            pan = new(args.Pointer.PointerId, point.Position, viewer.HorizontalOffset, viewer.VerticalOffset);
            args.Handled = true;
        };
        surface.PointerMoved += (_, args) =>
        {
            if (pan is not Pan start || start.Pointer != args.Pointer.PointerId) return;
            var at = args.GetCurrentPoint(viewer).Position;
            viewer.ChangeView(start.X + start.Origin.X - at.X, start.Y + start.Origin.Y - at.Y, null, true);
            args.Handled = true;
        };
        surface.PointerReleased += (_, args) =>
        {
            if (pan?.Pointer != args.Pointer.PointerId) return;
            pan = null;
            surface.ReleasePointerCapture(args.Pointer);
            args.Handled = true;
        };
        surface.PointerCaptureLost += (_, args) => { if (pan?.Pointer == args.Pointer.PointerId) pan = null; };
        surface.PointerWheelChanged += (_, args) =>
        {
            if (width == 0 || drag != null) return;
            var at = args.GetCurrentPoint(viewer);
            var zoom = Math.Clamp(viewer.ZoomFactor * (at.Properties.MouseWheelDelta > 0 ? 1.25f : .8f), 1, 32);
            double scale = zoom / viewer.ZoomFactor;
            viewer.ChangeView((viewer.HorizontalOffset + at.Position.X) * scale - at.Position.X,
                (viewer.VerticalOffset + at.Position.Y) * scale - at.Position.Y, zoom, true);
            args.Handled = true;
        };
    }

    private void FitProof()
    {
        if (width == 0 || resultView.ActualWidth <= 1 || resultView.ActualHeight <= 1) return;
        double scale = Math.Min((resultView.ActualWidth - 1) / width, (resultView.ActualHeight - 1) / height);
        proofSheet.Width = Math.Max(1, width * scale);
        proofSheet.Height = Math.Max(1, height * scale);
        QueueDetail(true);
    }

    private async void QueueDetail(bool proof)
    {
        var version = proof ? ++proofVersion : ++sourceVersion;
        var tile = proof ? proofTile : sourceTile;
        var image = proof ? proofSheet : sheet;
        var viewport = proof ? resultView : view;
        ulong? revision = proof ? token : null;
        tile.Source = null;
        bool Current() => !hostClosing && hostIndex == (proof ? 1 : 0) &&
            version == (proof ? proofVersion : sourceVersion) && (!proof || revision.HasValue && token == revision);
        if (Math.Max(width, height) <= 2400 || !Current()) return;
        await Task.Delay(135);
        if (!Current() || !(image.Width > 0) || !(image.Height > 0)) return;
        await GuardAsync(async () =>
        {
            var transform = viewport.TransformToVisual(image);
            var from = transform.TransformPoint(new Point(0, 0));
            var to = transform.TransformPoint(new Point(viewport.ActualWidth, viewport.ActualHeight));
            int x = Math.Clamp((int)Math.Floor(from.X * width / image.Width), 0, width);
            int y = Math.Clamp((int)Math.Floor(from.Y * height / image.Height), 0, height);
            int w = Math.Min(width, (int)Math.Ceiling(to.X * width / image.Width)) - x;
            int h = Math.Min(height, (int)Math.Ceiling(to.Y * height / image.Height)) - y;
            if (w is < 1 or > 2048 || h is < 1 or > 2048) return;
            var bitmap = await BitmapAsync(await CallAsync(new { op = "detail", rect = new[] { x, y, w, h }, proof, token = revision }));
            if (!Current()) return;
            tile.Width = w * image.Width / width;
            tile.Height = h * image.Height / height;
            tile.Margin = new Thickness(x * image.Width / width, y * image.Height / height, 0, 0);
            tile.Source = bitmap;
        });
    }

    private void BuildMaskGuide()
    {
        Grid Shortcut(string keys, string action) => RustyUi.Cells((RustyUi.Badge(keys), 1), (Note(action), 1.7));
        var capture = Section(Heading("Select a region"),
            Note("Press F8 inside Mask. Drag on the frozen screen and release. Esc or right-click cancels."),
            CaptureToggle(), Note("Off by default. The global shortcut only works while Mask is running."));
        var limits = Section(Heading("Open a local image"),
            Note("Choose a PNG, JPEG, BMP or WebP up to 256 MiB, 40 megapixels and 32,768 pixels per side."),
            Note("Large images use a reduced preview. Zoom in to inspect original pixels."));
        var review = Section(Heading("Check every area"),
            Note("Windows OCR can suggest emails, phone numbers, cards, identifiers and IP addresses. It can miss handwriting, small letters, rotated text and unusual formats."),
            Note("Check names, faces, addresses, signatures, QR codes and barcodes manually. Drag to add or move masks, pull the corners to resize and right-click for options."));
        var privacy = Section(Heading("Review before saving"),
            Note("Only black areas are hidden. Unchecked areas are visible. Hold to reveal temporarily shows the source. Inspect the output without editing outlines before copying (Ctrl+Shift+C) or saving a new PNG (Ctrl+S)."),
            Note("Only opaque flattened pixels leave Mask. Clear removes the image, rectangles and history from memory; exported files and clipboard copies are outside the app."));
        var shortcuts = Section(Heading("Review shortcuts"),
            Shortcut("Ctrl+O / Ctrl+V", "Open an image or paste a bitmap"),
            Shortcut("Shift+drag", "Add over an existing mask"),
            Shortcut("Wheel", "Zoom at the pointer"),
            Shortcut("Space+drag", "Pan, or use the middle button"),
            Shortcut("Arrow keys", "Move one pixel, or hold Shift for ten"),
            Shortcut("Delete", "Remove the selected mask"),
            Shortcut("Ctrl+Z / Ctrl+Y", "Undo or redo"));
        var left = new StackPanel { Spacing = 12, Children = { capture, limits, shortcuts } };
        var right = new StackPanel { Spacing = 12, Children = { review, privacy } };
        AddPage("Guide", "\uE897", new ScrollViewer { Content = new StackPanel
            { Padding = new Thickness(0, 0, 6, 0), Children = { RustyUi.Pair(left, right, 716) } } }, () =>
        {
            outputVisible = false;
            HideOriginal();
            CancelDrag();
            InvalidateProof();
            return Task.CompletedTask;
        }, Command("Open image", () => LoadAsync("open")));
    }
}
