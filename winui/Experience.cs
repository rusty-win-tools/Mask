using System.Text.Json;
using Microsoft.UI;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Automation;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Input;
using Microsoft.UI.Xaml.Media;
using Microsoft.UI.Xaml.Media.Imaging;
using Windows.Foundation;
using Windows.Storage.Streams;
using Windows.System;
using Windows.UI;
using Rectangle = Microsoft.UI.Xaml.Shapes.Rectangle;

namespace RustyPreview;

public sealed partial class MainWindow
{
    private sealed record MaskBox(int Left, int Top, int Right, int Bottom, string Kind, bool Enabled);
    private sealed record Drag(uint Pointer, Point Start, int? Index, Point? Anchor);

    private readonly Image source = new() { Stretch = Stretch.Fill };
    private readonly Image flattened = new() { Stretch = Stretch.Fill };
    private readonly Grid sheet = new() { Visibility = Visibility.Collapsed };
    private readonly Canvas layer = new() { Background = new SolidColorBrush(Colors.Transparent) };
    private readonly ScrollViewer view = Viewer();
    private readonly ScrollViewer resultView = Viewer();
    private readonly ListView masks = new() { MaxHeight = 220, SelectionMode = ListViewSelectionMode.Single };
    private readonly TextBlock summary = Note("Open an image, paste a bitmap, or select a screen region.");
    private readonly TextBlock warning = Note("Detection can miss names, text, faces, codes and signatures. Inspect the entire image.");
    private readonly TextBlock count = Heading("Masks");
    private readonly TextBlock selection = Note("Drag a rectangle to cover an area.");
    private readonly TextBlock reviewHint = Note("Drop one PNG, JPEG, BMP or WebP, or press F8 to select a region.\nOptional global capture is in Guide.");
    private readonly TextBlock proofHint = Note("Enable at least one mask in Review first.");
    private readonly TextBlock proofSummary = Note("");
    private readonly Button undo = new() { Content = "Undo" };
    private readonly Button redo = new() { Content = "Redo" };
    private readonly Button reveal = new() { Content = "Hold to reveal" };
    private readonly Button output = new() { Content = "Review output" };
    private readonly Button save = new() { Content = "Save PNG", IsEnabled = false };
    private readonly Button copy = new() { Content = "Copy image", IsEnabled = false };
    private readonly CheckBox reviewed = new() { Content = "I reviewed the whole image.", IsEnabled = false };
    private readonly StackPanel selectedTools = new() { Spacing = 8 };
    private readonly ProgressRing loading = new() { IsActive = false };
    private readonly ProgressRing preparing = new() { IsActive = false };
    private readonly ContentControl editor = new() { HorizontalContentAlignment = HorizontalAlignment.Stretch, VerticalContentAlignment = VerticalAlignment.Stretch };
    private MaskBox[] boxes = [];
    private int width, height, selected = -1, active;
    private ulong? token;
    private bool busy, dirty, outputVisible, revealing;
    private Drag? drag;

    private static ScrollViewer Viewer() => new()
    {
        ZoomMode = ZoomMode.Enabled, MinZoomFactor = 1, MaxZoomFactor = 32,
        HorizontalScrollMode = ScrollMode.Enabled, HorizontalScrollBarVisibility = ScrollBarVisibility.Auto,
        VerticalScrollBarVisibility = ScrollBarVisibility.Auto, HorizontalContentAlignment = HorizontalAlignment.Center,
        VerticalContentAlignment = VerticalAlignment.Center
    };

    private static TextBlock Note(string text) => new() { Text = text, FontSize = 13, TextWrapping = TextWrapping.Wrap };

    private static StackPanel Bar(params UIElement[] children)
    {
        var row = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 7 };
        foreach (var item in children) row.Children.Add(item);
        return row;
    }

    private static Grid Layout(FrameworkElement title, FrameworkElement body, FrameworkElement footer)
    {
        var grid = new Grid { RowSpacing = 10 };
        grid.RowDefinitions.Add(new RowDefinition { Height = GridLength.Auto });
        grid.RowDefinitions.Add(new RowDefinition());
        grid.RowDefinitions.Add(new RowDefinition { Height = GridLength.Auto });
        Grid.SetRow(body, 1);
        Grid.SetRow(footer, 2);
        grid.Children.Add(title);
        grid.Children.Add(body);
        grid.Children.Add(footer);
        return grid;
    }

    private StackPanel Zoom(ScrollViewer viewer)
    {
        Button Step(string label, float factor)
        {
            var button = new Button { Content = label };
            AutomationProperties.SetName(button, factor == 0 ? "Fit image" : factor < 1 ? "Zoom out" : "Zoom in");
            button.Click += (_, _) =>
            {
                if (factor == 0) viewer.ChangeView(0, 0, 1);
                else if (viewer == view && selected >= 0) CenterSelected(Math.Clamp(viewer.ZoomFactor * factor, 1, 32));
                else viewer.ChangeView(null, null, Math.Clamp(viewer.ZoomFactor * factor, 1, 32));
            };
            return button;
        }
        var level = Caption("1.0×");
        level.VerticalAlignment = VerticalAlignment.Center;
        viewer.ViewChanged += (_, _) => level.Text = $"{viewer.ZoomFactor:F1}×";
        return Bar(Step("−", .7f), Step("Fit", 0), Step("+", 1.45f), level);
    }

    private async Task RunAsync(Func<Task> action)
    {
        if (busy || drag != null || pan != null) return;
        busy = true;
        loading.IsActive = preparing.IsActive = true;
        editor.IsEnabled = false;
        HideOriginal();
        try
        {
            await action();
            if (outputVisible && active > 0 && token == null) await PrepareAsync();
        }
        finally
        {
            editor.IsEnabled = true;
            loading.IsActive = preparing.IsActive = false;
            busy = false;
            EnableExport();
        }
    }

    private Button Command(string title, Func<Task> work, bool primary = false) =>
        ActionButton(title, () => RunAsync(work), primary);

    private void BuildPages()
    {
        ReceivePathsAsync = paths => RunAsync(() => LoadAsync("open", paths));
        CanClosePreviewAsync = async () => !busy && drag == null && (!dirty || await ConfirmDiscardAsync());
        AutomationProperties.SetName(source, "Source image with editable mask rectangles");
        AutomationProperties.SetName(masks, "Detected and manual masks");
        AutomationProperties.SetName(flattened, "Flattened redacted output");
        sheet.Children.Add(source);
        sheet.Children.Add(sourceTile);
        sheet.Children.Add(layer);
        view.Content = sheet;
        ConnectMaskInput();
        view.SizeChanged += (_, _) => FitSheet();
        layer.PointerPressed += StartDrag;
        layer.PointerMoved += MoveDrag;
        layer.PointerReleased += FinishDrag;
        layer.PointerCaptureLost += (_, e) => { if (drag?.Pointer == e.Pointer.PointerId) CancelDrag(); };
        layer.PointerCanceled += (_, e) => { if (drag?.Pointer == e.Pointer.PointerId) CancelDrag(); };
        masks.SelectionChanged += (_, _) =>
        {
            if (!busy && drag == null)
            {
                selected = masks.SelectedIndex;
                UpdateSelection();
                CenterSelected();
            }
        };
        undo.Click += async (_, _) => await GuardAsync(() => RunAsync(() => EditAsync(new { op = "undo" })));
        redo.Click += async (_, _) => await GuardAsync(() => RunAsync(() => EditAsync(new { op = "redo" })));
        output.Style = StyleFor("AccentButtonStyle");
        output.Click += (_, _) => GoTo(1);
        BuildReveal();
        Button Nudge(string icon, string title, int dx, int dy)
        {
            var button = IconButton(icon, title);
            button.Click += async (_, _) => await GuardAsync(() => RunAsync(() => EditAsync(new { op = "move", index = selected, dx, dy })));
            return button;
        }
        selectedTools.Children.Add(Bar(
            Command("Grow", () => EditAsync(new { op = "adjust", index = selected, grow = true })),
            Command("Shrink", () => EditAsync(new { op = "adjust", index = selected, grow = false })),
            Command("Remove", () => EditAsync(new { op = "remove", index = selected }))));
        selectedTools.Children.Add(Bar(
            Nudge("\uE72B", "Move left one pixel", -1, 0), Nudge("\uE74A", "Move up one pixel", 0, -1),
            Nudge("\uE74B", "Move down one pixel", 0, 1), Nudge("\uE72A", "Move right one pixel", 1, 0)));
        var rail = new StackPanel { Spacing = 10, Children =
        {
            count, Note("Unchecked items stay visible in the export."), masks, selection, selectedTools,
            Command("Center selection", () => { CenterSelected(Math.Max(3, view.ZoomFactor)); return Task.CompletedTask; }),
            Heading("Manual review"), Note("Drag to add a mask. Drag a box to move it, or pull a selected corner to resize. Shift+drag adds over a box."),
            output
        }};
        var tools = new ScrollViewer { Content = Card(rail) };
        reviewHint.VerticalAlignment = VerticalAlignment.Center;
        reviewHint.HorizontalAlignment = HorizontalAlignment.Center;
        var toolbar = Row(Bar(undo, redo), Caption(""), Zoom(view));
        var left = Layout(toolbar, Card(new Grid { Children = { view, reviewHint } }), Row(reveal, summary, Caption("")));
        var area = new Grid { ColumnSpacing = 12 };
        area.ColumnDefinitions.Add(new ColumnDefinition());
        area.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(278) });
        Grid.SetColumn(tools, 1);
        area.Children.Add(left);
        area.Children.Add(tools);
        editor.Content = area;
        var clear = Command("Clear", async () =>
        {
            if (width == 0 || !await ConfirmDiscardAsync()) return;
            await CallAsync(new { op = "clear" });
            Reset();
        });
        Reset();
        AddPage("Review", "\uE8A7", Layout(warning, new Grid { Children = { editor, loading } }, new Grid()), () =>
        {
            outputVisible = false;
            CancelDrag();
            HideOriginal();
            InvalidateProof();
            QueueDetail(false);
            return Task.CompletedTask;
        }, Bar(clear, Command("Select region", () => LoadAsync("region")), Command("Paste", () => LoadAsync("paste")),
            Command("Open image", () => LoadAsync("open"), true)));
        BuildOutput();
        BuildMaskGuide();
    }

    private void BuildReveal()
    {
        reveal.AddHandler(UIElement.PointerPressedEvent, new PointerEventHandler((_, e) =>
        {
            if (e.GetCurrentPoint(reveal).Properties.IsLeftButtonPressed) ShowOriginal();
        }), true);
        foreach (var evt in new[] { UIElement.PointerReleasedEvent, UIElement.PointerCaptureLostEvent, UIElement.PointerCanceledEvent, UIElement.PointerExitedEvent })
            reveal.AddHandler(evt, new PointerEventHandler((_, _) => HideOriginal()), true);
        reveal.AddHandler(UIElement.KeyDownEvent, new KeyEventHandler((_, e) =>
        {
            if (e.Key == VirtualKey.Space) ShowOriginal();
        }), true);
        reveal.AddHandler(UIElement.KeyUpEvent, new KeyEventHandler((_, e) =>
        {
            if (e.Key == VirtualKey.Space) HideOriginal();
        }), true);
        reveal.LostFocus += (_, _) => HideOriginal();
        Activated += (_, e) => { if (e.WindowActivationState == WindowActivationState.Deactivated) HideOriginal(); };
    }

    private void ShowOriginal()
    {
        if (revealing || busy || drag != null || pan != null || width == 0) return;
        revealing = true;
        warning.Text = "Original visible while held. Release to restore the masked preview.";
        DrawOverlay();
    }

    private void HideOriginal()
    {
        if (!revealing) return;
        revealing = false;
        warning.Text = "Detection can miss names, text, faces, codes and signatures. Inspect the entire image.";
        DrawOverlay();
    }

    private void BuildOutput()
    {
        proofSheet.Children.Add(flattened);
        proofSheet.Children.Add(proofTile);
        resultView.Content = proofSheet;
        resultView.SizeChanged += (_, _) => FitProof();
        WireView(resultView, proofSheet);
        reviewed.Checked += (_, _) => EnableExport();
        reviewed.Unchecked += (_, _) => EnableExport();
        save.Style = StyleFor("AccentButtonStyle");
        save.Click += async (_, _) => await GuardAsync(() => RunAsync(() => ExportAsync(false)));
        copy.Click += async (_, _) => await GuardAsync(() => RunAsync(() => ExportAsync(true)));
        proofHint.HorizontalAlignment = HorizontalAlignment.Center;
        proofHint.VerticalAlignment = VerticalAlignment.Center;
        var top = Row(Zoom(resultView), proofSummary, ActionButton("Edit masks", () => { GoTo(0); return Task.CompletedTask; }));
        var body = Card(new Grid { Children = { resultView, proofHint, preparing } });
        var review = Row(reviewed, Note("Only solid black masks are applied. Check fine print, faces, codes and every edge."),
            Bar(saveName, Label(".png")));
        AutomationProperties.SetName(saveName, "New PNG file name");
        AddPage("Output preview", "\uE7B3", Layout(top, body, review), async () =>
        {
            outputVisible = true;
            HideOriginal();
            CancelDrag();
            InvalidateProof();
            if (active > 0) await RunAsync(PrepareAsync);
        }, Bar(copy, save));
    }

    private Task<bool> ConfirmDiscardAsync() => ConfirmAsync("Discard this review?",
        "The in-memory image, mask positions and undo history will be removed. Saved copies are unchanged.", "Discard");

    private void Reset()
    {
        source.Source = null;
        sourceVersion++;
        sourceTile.Source = null;
        saveName.Text = "Redacted";
        sheet.Visibility = Visibility.Collapsed;
        layer.Children.Clear();
        reviewHint.Visibility = Visibility.Visible;
        undo.IsEnabled = redo.IsEnabled = output.IsEnabled = reveal.IsEnabled = false;
        selected = -1;
        width = height = active = 0;
        boxes = [];
        masks.Items.Clear();
        dirty = false;
        count.Text = "Masks";
        summary.Text = "Open an image, paste a bitmap, or select a screen region.";
        UpdateSelection();
        InvalidateProof();
    }

    private static async Task<BitmapImage> BitmapAsync(JsonElement data)
    {
        using var stream = new InMemoryRandomAccessStream();
        using (var writer = new DataWriter(stream))
        {
            writer.WriteBytes(data.GetProperty("image").GetBytesFromBase64());
            await writer.StoreAsync();
            writer.DetachStream();
        }
        stream.Seek(0);
        var bitmap = new BitmapImage();
        await bitmap.SetSourceAsync(stream);
        return bitmap;
    }

    private async Task LoadAsync(string op, string[]? paths = null)
    {
        if (op == "open" && paths == null)
        {
            if (await OpenFileAsync(".png", ".jpg", ".jpeg", ".bmp", ".webp") is not string picked) return;
            paths = [picked];
        }
        if (dirty && !await ConfirmDiscardAsync()) return;
        var data = await CallAsync(new { op = op == "open" ? "import" : op, paths, hwnd = (long)Hwnd, stage = true });
        if (data.ValueKind == JsonValueKind.Null) return;
        var ticket = data.GetProperty("ticket").GetUInt64();
        BitmapImage bitmap;
        bool committed = false;
        try
        {
            bitmap = await BitmapAsync(data);
            await CallAsync(new { op = "accept_input", ticket });
            committed = true;
        }
        finally
        {
            if (!committed) await CallAsync(new { op = "discard_input", ticket });
        }
        if (hostIndex != 0) GoTo(0);
        Reset();
        Apply(data);
        FitSheet();
        view.ChangeView(0, 0, 1, true);
        source.Source = bitmap;
        summary.Text = $"{width} × {height} px · {data.GetProperty("status").GetString()}" +
            (Math.Max(width, height) > 2400 ? " · Reduced preview" : "");
        reviewHint.Visibility = Visibility.Collapsed;
        sheet.Visibility = Visibility.Visible;
        reveal.IsEnabled = true;
        QueueDetail(false);
    }

    private async Task EditAsync(object request)
    {
        Apply(await CallAsync(request));
        CenterSelected();
    }

    private void Apply(JsonElement data)
    {
        InvalidateProof();
        width = data.GetProperty("width").GetInt32();
        height = data.GetProperty("height").GetInt32();
        active = data.GetProperty("active").GetInt32();
        dirty = data.GetProperty("dirty").GetBoolean();
        undo.IsEnabled = data.GetProperty("undo").GetBoolean();
        redo.IsEnabled = data.GetProperty("redo").GetBoolean();
        selected = data.GetProperty("selected").Deserialize<int?>() ?? -1;
        boxes = data.GetProperty("marks").Deserialize<MaskBox[]>(new JsonSerializerOptions { PropertyNameCaseInsensitive = true }) ?? [];
        count.Text = $"Masks · {active} of {boxes.Length} on";
        output.IsEnabled = active > 0;
        masks.Items.Clear();
        for (int i = 0; i < boxes.Length; i++)
        {
            int index = i;
            var box = boxes[i];
            var check = new CheckBox { MinWidth = 30, IsChecked = box.Enabled };
            AutomationProperties.SetName(check, $"Cover {box.Kind} mask {i + 1} in exports");
            check.Click += async (_, _) =>
            {
                check.IsChecked = box.Enabled;
                await GuardAsync(() => RunAsync(() => EditAsync(new { op = "toggle", index })));
            };
            var row = Bar(check, Label($"{i + 1} · {box.Kind}"));
            row.ContextFlyout = MaskMenu(index);
            ToolTipService.SetToolTip(row, $"{box.Right - box.Left} × {box.Bottom - box.Top} pixels at {box.Left}, {box.Top}");
            masks.Items.Add(row);
        }
        masks.SelectedIndex = selected;
        UpdateSelection();
    }

    private void UpdateSelection()
    {
        selectedTools.Visibility = ShowIf(selected >= 0);
        if (selected >= 0 && selected < boxes.Length)
        {
            var box = boxes[selected];
            selection.Text = $"{box.Kind} · {box.Right - box.Left} × {box.Bottom - box.Top} at {box.Left}, {box.Top}";
            masks.ScrollIntoView(masks.Items[selected]);
        }
        else selection.Text = "Drag a rectangle to cover an area.";
        DrawOverlay();
    }

    private void FitSheet()
    {
        if (width == 0 || view.ActualWidth <= 1 || view.ActualHeight <= 1) return;
        double scale = Math.Min((view.ActualWidth - 1) / width, (view.ActualHeight - 1) / height);
        sheet.Width = Math.Max(1, width * scale);
        sheet.Height = Math.Max(1, height * scale);
        DrawOverlay();
        QueueDetail(false);
    }

    private static Point[] Corners(MaskBox box) => [new(box.Left, box.Top), new(box.Right, box.Top),
        new(box.Right, box.Bottom), new(box.Left, box.Bottom)];

    private void DrawOverlay(int? moving = null)
    {
        layer.Children.Clear();
        if (width == 0 || !double.IsFinite(sheet.Width)) return;
        for (int i = 0; i < boxes.Length; i++)
        {
            if (moving == i) continue;
            var box = boxes[i];
            DrawBox(box.Left, box.Top, box.Right, box.Bottom, box.Enabled, i == selected);
        }
        if (selected < 0 || selected >= boxes.Length || moving == selected) return;
        double size = 8 / view.ZoomFactor;
        foreach (var p in Corners(boxes[selected]))
        {
            var handle = new Rectangle { Width = size, Height = size, Fill = new SolidColorBrush(Colors.DeepSkyBlue),
                Stroke = new SolidColorBrush(Colors.White), StrokeThickness = 1 / view.ZoomFactor };
            Canvas.SetLeft(handle, p.X * sheet.Width / width - size / 2);
            Canvas.SetTop(handle, p.Y * sheet.Height / height - size / 2);
            layer.Children.Add(handle);
        }
    }

    private void DrawBox(double left, double top, double right, double bottom, bool enabled, bool focus)
    {
        var rectangle = new Rectangle
        {
            Width = Math.Max(1 / view.ZoomFactor, (right - left) * sheet.Width / width),
            Height = Math.Max(1 / view.ZoomFactor, (bottom - top) * sheet.Height / height),
            Fill = enabled && !revealing ? new SolidColorBrush(Colors.Black) : null,
            Stroke = new SolidColorBrush(!enabled ? Colors.DarkOrange : focus || revealing ? Colors.DeepSkyBlue : Colors.Black),
            StrokeThickness = (focus || !enabled ? 2 : 1) / view.ZoomFactor
        };
        Canvas.SetLeft(rectangle, left * sheet.Width / width);
        Canvas.SetTop(rectangle, top * sheet.Height / height);
        layer.Children.Add(rectangle);
    }

    private Point Pixel(PointerRoutedEventArgs args)
    {
        var p = args.GetCurrentPoint(layer).Position;
        return new Point(Math.Clamp(p.X * width / sheet.Width, 0, width), Math.Clamp(p.Y * height / sheet.Height, 0, height));
    }

    private void StartDrag(object sender, PointerRoutedEventArgs args)
    {
        if (busy || revealing || drag != null || pan != null || width == 0 || !args.GetCurrentPoint(layer).Properties.IsLeftButtonPressed) return;
        if (!layer.CapturePointer(args.Pointer)) return;
        int? index = null;
        Point? anchor = null;
        Point start = Pixel(args);
        if (!args.KeyModifiers.HasFlag(VirtualKeyModifiers.Shift))
        {
            if (selected >= 0)
            {
                var corners = Corners(boxes[selected]);
                for (int i = 0; i < corners.Length; i++)
                {
                    if (Math.Abs(start.X - corners[i].X) * sheet.Width / width * view.ZoomFactor > 7 ||
                        Math.Abs(start.Y - corners[i].Y) * sheet.Height / height * view.ZoomFactor > 7) continue;
                    index = selected;
                    anchor = corners[(i + 2) % 4];
                    break;
                }
            }
            for (int i = boxes.Length - 1; index == null && i >= 0; i--)
            {
                var box = boxes[i];
                if (start.X >= box.Left && start.X <= box.Right && start.Y >= box.Top && start.Y <= box.Bottom) index = i;
            }
        }
        drag = new Drag(args.Pointer.PointerId, start, index, anchor);
        masks.SelectedIndex = selected = index ?? -1;
        UpdateSelection();
        args.Handled = true;
    }

    private void MoveDrag(object sender, PointerRoutedEventArgs args)
    {
        if (drag is not Drag d || d.Pointer != args.Pointer.PointerId) return;
        DrawOverlay(d.Index);
        var point = Pixel(args);
        var start = d.Anchor ?? d.Start;
        if (d.Index is int index && d.Anchor == null)
        {
            var box = boxes[index];
            double w = box.Right - box.Left, h = box.Bottom - box.Top;
            double x = Math.Clamp(box.Left + point.X - start.X, 0, width - w);
            double y = Math.Clamp(box.Top + point.Y - start.Y, 0, height - h);
            DrawBox(x, y, x + w, y + h, box.Enabled, true);
        }
        else DrawBox(Math.Min(start.X, point.X), Math.Min(start.Y, point.Y), Math.Max(start.X, point.X), Math.Max(start.Y, point.Y),
            d.Index == null || boxes[d.Index.Value].Enabled, true);
    }

    private void CancelDrag()
    {
        drag = null;
        pan = null;
        layer.ReleasePointerCaptures();
        proofSheet.ReleasePointerCaptures();
        DrawOverlay();
    }

    private async void FinishDrag(object sender, PointerRoutedEventArgs args)
    {
        if (drag is not Drag d || d.Pointer != args.Pointer.PointerId) return;
        var p = Pixel(args);
        CancelDrag();
        args.Handled = true;
        if (d.Start.X == p.X && d.Start.Y == p.Y) return;
        object command;
        if (d.Index is int index && d.Anchor == null)
            command = new { op = "move", index, dx = (int)Math.Round(p.X - d.Start.X), dy = (int)Math.Round(p.Y - d.Start.Y) };
        else
        {
            var start = d.Anchor ?? d.Start;
            command = new { op = "draw", index = d.Index, rect = new[] { start.X, start.Y, p.X, p.Y } };
        }
        await GuardAsync(() => RunAsync(() => EditAsync(command)));
    }

    private void EnableExport() =>
        save.IsEnabled = copy.IsEnabled = !busy && token.HasValue && reviewed.IsChecked == true && active > 0;

    private void InvalidateProof()
    {
        token = null;
        proofVersion++;
        proofTile.Source = null;
        flattened.Source = null;
        proofHint.Visibility = Visibility.Visible;
        proofSummary.Text = "";
        reviewed.IsEnabled = false;
        reviewed.IsChecked = false;
        EnableExport();
    }

    private async Task PrepareAsync()
    {
        InvalidateProof();
        if (active == 0) return;
        var proof = await CallAsync(new { op = "proof" });
        var bitmap = await BitmapAsync(proof);
        if (!outputVisible) return;
        resultView.ChangeView(0, 0, 1, true);
        flattened.Source = bitmap;
        token = proof.GetProperty("token").GetUInt64();
        FitProof();
        proofSummary.Text = $"{active} solid masks · {boxes.Length - active} unchecked areas left visible · {width} × {height} px";
        proofHint.Visibility = Visibility.Collapsed;
        reviewed.IsEnabled = true;
    }

    private async Task ExportAsync(bool toClipboard)
    {
        if (token is not ulong revision || reviewed.IsChecked != true || active == 0) return;
        var action = toClipboard ? "Copy image" : "Save PNG";
        string name = saveName.Text.Trim();
        if (!toClipboard && name.EndsWith(".png", StringComparison.OrdinalIgnoreCase)) name = name[..^4];
        if (!toClipboard && string.IsNullOrWhiteSpace(name)) { Notify("Enter a name for the PNG."); return; }
        string? folder = toClipboard ? null : await OpenFolderAsync();
        if (!toClipboard && folder == null) return;
        string path = toClipboard ? "Copy a flattened image to the clipboard." : $"Write a new {name}.png in {folder}. Existing names will be numbered.";
        if (!await ConfirmAsync("Ready to export?", $"{active} black masks will be permanent. {boxes.Length - active} unchecked masks will NOT cover their areas. Other details remain visible.\n\n{path}", action)) return;
        if (token != revision || reviewed.IsChecked != true) return;
        var result = await CallAsync(new { op = toClipboard ? "copy" : "save", token = revision, reviewed = true, folder, name });
        if (!toClipboard) dirty = false;
        InvalidateProof();
        Notify(toClipboard ? "Copied the flattened image." : $"Saved {result.GetProperty("path").GetString()}", InfoBarSeverity.Success);
    }
}
