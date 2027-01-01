using GHelper.Overlay;
using GHelper.Properties;
using GHelper.UI;
using System.Diagnostics;

namespace GHelper
{
    internal sealed class OverlayExclusions : RForm
    {
        private readonly ComboBox process = new() { Location = new(12, 34), Width = 255, MaxDropDownItems = 15 };
        private readonly ListBox list = new() { Location = new(12, 70), Size = new(420, 180), HorizontalScrollbar = true };
        private readonly HashSet<string> names = new(HardwareOverlay.GetExclusions(), StringComparer.OrdinalIgnoreCase);

        internal OverlayExclusions()
        {
            SuspendLayout();
            AutoScaleDimensions = new SizeF(96, 96);
            AutoScaleMode = AutoScaleMode.Dpi;
            ClientSize = new Size(444, 295);
            Text = Strings.Overlay + " — " + Strings.OverlayExclusions;
            FormBorderStyle = FormBorderStyle.FixedDialog;
            StartPosition = FormStartPosition.CenterParent;
            ShowInTaskbar = ShowIcon = MaximizeBox = MinimizeBox = false;

            var label = new Label { Location = new(12, 10), AutoSize = true, Text = Strings.OverlayProcess };
            var browse = new RButton { Location = new(273, 31), Size = new(82, 29), Text = Strings.Browse };
            var add = new RButton { Location = new(361, 31), Size = new(71, 29), Text = Strings.Add };
            var remove = new RButton { Location = new(12, 254), Size = new(110, 29), Text = Strings.Remove, Enabled = false };
            var apply = new RButton { Location = new(322, 254), Size = new(110, 29), Text = Strings.Apply };
            Controls.AddRange([label, process, browse, add, list, remove, apply]);
            process.AccessibleName = label.Text;
            list.AccessibleName = Strings.OverlayExclusions;
            list.Sorted = true;
            foreach (string name in names) list.Items.Add(name + ".exe");

            process.DropDown += (_, _) => LoadProcesses();
            browse.Click += (_, _) =>
            {
                using var file = new OpenFileDialog { Filter = "*.exe|*.exe", RestoreDirectory = true };
                if (file.ShowDialog(this) != DialogResult.OK) return;
                if (file.SafeFileName.EndsWith(".exe", StringComparison.OrdinalIgnoreCase)) AddProcess(file.SafeFileName);
                else MessageBox.Show(this, Strings.InvalidProcessName, Text, MessageBoxButtons.OK, MessageBoxIcon.Warning);
            };
            add.Click += (_, _) => AddProcess(process.Text);
            list.SelectedIndexChanged += (_, _) => remove.Enabled = list.SelectedIndex >= 0;
            remove.Click += (_, _) =>
            {
                if (list.SelectedItem is not string item) return;
                names.Remove(item[..^4]);
                list.Items.Remove(item);
            };
            apply.Click += (_, _) =>
            {
                if (!string.IsNullOrWhiteSpace(process.Text) && !AddProcess(process.Text)) return;
                if (names.SetEquals(HardwareOverlay.GetExclusions())) { DialogResult = DialogResult.Cancel; return; }
                if (names.Count == 0) AppConfig.Remove("overlay_exclude");
                else AppConfig.Set("overlay_exclude", string.Join(",", names));
                DialogResult = DialogResult.OK;
            };
            AcceptButton = add;
            ResumeLayout(true);
            InitTheme();
            process.BackColor = list.BackColor = buttonMain;
            process.ForeColor = list.ForeColor = foreMain;
        }

        private void LoadProcesses()
        {
            var running = new HashSet<string>(StringComparer.OrdinalIgnoreCase);
            foreach (var p in Process.GetProcesses())
            {
                using (p)
                {
                    try { running.Add(p.ProcessName + ".exe"); }
                    catch (InvalidOperationException) { } // Exited during enumeration.
                }
            }
            string input = process.Text;
            process.Items.Clear();
            process.Items.AddRange(running.Order(StringComparer.OrdinalIgnoreCase).ToArray());
            process.Text = input;
        }

        private bool AddProcess(string input)
        {
            string name = input.Trim();
            if (name.EndsWith(".exe", StringComparison.OrdinalIgnoreCase)) name = name[..^4].TrimEnd();
            if (string.IsNullOrWhiteSpace(name) || name.Contains(',') || name.IndexOfAny(Path.GetInvalidFileNameChars()) >= 0)
            {
                MessageBox.Show(this, Strings.InvalidProcessName, Text, MessageBoxButtons.OK, MessageBoxIcon.Warning);
                return false;
            }
            if (names.Add(name)) list.Items.Add(name + ".exe");
            list.SelectedIndex = list.FindStringExact(name + ".exe");
            process.Text = "";
            process.Focus();
            return true;
        }
    }
}
