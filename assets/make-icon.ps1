Add-Type -ReferencedAssemblies System.Drawing @'
using System; using System.Collections.Generic; using System.Drawing; using System.Drawing.Drawing2D;
using System.Drawing.Imaging; using System.IO;
public static class IconMaker {
    static GraphicsPath Rounded(float x, float y, float w, float h, float r) {
        var p = new GraphicsPath(); float d = r * 2;
        p.AddArc(x, y, d, d, 180, 90); p.AddArc(x + w - d, y, d, d, 270, 90);
        p.AddArc(x + w - d, y + h - d, d, d, 0, 90); p.AddArc(x, y + h - d, d, d, 90, 90);
        p.CloseFigure(); return p;
    }
    static Bitmap Draw(int size) {
        const int over = 4;
        using (var big = new Bitmap(size * over, size * over, PixelFormat.Format32bppArgb)) {
            using (var g = Graphics.FromImage(big)) {
                g.SmoothingMode = SmoothingMode.AntiAlias;
                g.ScaleTransform(size * over / 256f, size * over / 256f);
                var area = new RectangleF(0, 0, 256, 256);
                using (var back = Rounded(4, 4, 248, 248, 56))
                using (var fill = new LinearGradientBrush(area, Color.FromArgb(76, 92, 240), Color.FromArgb(20, 170, 190), 50f))
                    g.FillPath(fill, back);
                bool small = size < 32;
                g.TranslateTransform(128, 128); g.RotateTransform(40);
                float s = small ? 1.12f : 1f; g.ScaleTransform(s, s);
                g.TranslateTransform(-128, -134);
                float needle = small ? 20 : 12;
                g.FillPolygon(Brushes.White, new[] { new PointF(128 - needle / 2, 160), new PointF(128 + needle / 2, 160), new PointF(128, 240) });
                using (var cap = Rounded(78, 34, 100, 26, 12)) g.FillPath(Brushes.White, cap);
                g.FillPolygon(Brushes.White, new[] { new PointF(94, 50), new PointF(162, 50), new PointF(170, 140), new PointF(86, 140) });
                using (var collar = Rounded(62, 134, 132, 30, 14)) g.FillPath(Brushes.White, collar);
                if (!small) {
                    g.TranslateTransform(128, 98); g.RotateTransform(-40);
                    using (var ink = new SolidBrush(Color.FromArgb(52, 104, 226)))
                        g.FillPolygon(ink, new[] { new PointF(-14, -22), new PointF(24, 0), new PointF(-14, 22) });
                }
            }
            var result = new Bitmap(size, size, PixelFormat.Format32bppArgb);
            using (var g = Graphics.FromImage(result)) {
                g.InterpolationMode = InterpolationMode.HighQualityBicubic; g.PixelOffsetMode = PixelOffsetMode.HighQuality;
                g.DrawImage(big, new Rectangle(0, 0, size, size));
            }
            return result;
        }
    }
    static byte[] Dib(Bitmap b) {
        int n = b.Width; var m = new MemoryStream(); var w = new BinaryWriter(m);
        w.Write(40); w.Write(n); w.Write(n * 2); w.Write((short)1); w.Write((short)32); w.Write(new byte[24]);
        for (int y = n - 1; y >= 0; y--) for (int x = 0; x < n; x++) w.Write(b.GetPixel(x, y).ToArgb());
        w.Write(new byte[(n + 31) / 32 * 4 * n]); return m.ToArray();
    }
    public static void Save(string path, string preview) {
        var sizes = new[] { 16, 20, 24, 32, 40, 48, 64, 256 }; var images = new List<byte[]>();
        foreach (int n in sizes) using (var b = Draw(n)) {
            if (n == 256) { var m = new MemoryStream(); b.Save(m, ImageFormat.Png); images.Add(m.ToArray()); }
            else images.Add(Dib(b));
        }
        using (var w = new BinaryWriter(File.Create(path))) {
            w.Write((short)0); w.Write((short)1); w.Write((short)sizes.Length); int at = 6 + 16 * sizes.Length;
            for (int i = 0; i < sizes.Length; i++) {
                w.Write((byte)sizes[i]); w.Write((byte)sizes[i]); w.Write((short)0); w.Write((short)1); w.Write((short)32);
                w.Write(images[i].Length); w.Write(at); at += images[i].Length;
            }
            foreach (var image in images) w.Write(image);
        }
        if (preview != "") using (var sheet = new Bitmap(520, 270)) using (var g = Graphics.FromImage(sheet)) {
            g.Clear(Color.FromArgb(32, 32, 32)); g.FillRectangle(Brushes.WhiteSmoke, 390, 0, 130, 270); int x = 4, y = 4;
            foreach (int n in new[] { 256, 64, 48, 32, 24, 20, 16 }) using (var b = Draw(n)) {
                g.DrawImage(b, x, y, n, n); if (n < 256) g.DrawImage(b, 400, y, n, n);
                if (n == 256) x = 280; else y += n + 6;
            }
            sheet.Save(preview);
        }
    }
}
'@
[IconMaker]::Save("$PSScriptRoot\pinexec.ico", "$args")
