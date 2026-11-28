using GHelper.Gpu;
using GHelper.Properties;
using System.Diagnostics;

namespace GHelper;

public partial class SettingsForm
{
    private int[] vramOptions = [];
    private int selectedVram = -1;

    private void InitVramAllocation()
    {
        labelVram.Text = Strings.APUMemory;
        comboVram.AccessibleName = Strings.APUMemory;
        buttonVramApply.Text = Strings.Apply;
        comboVram.SelectedIndexChanged += (_, _) => UpdateVramApplyButton();
        buttonVramApply.Click += (_, _) =>
        {
            int index = comboVram.SelectedIndex;
            if (index >= 0 && index < vramOptions.Length)
                ApplyVramAllocation(vramOptions[index], this);
        };
    }

    private void RefreshVramAllocation()
    {
        if (!Px13VramAllocation.IsPx13 || Program.acpi is null) return;

        vramOptions = Program.acpi.GetVramOptions(out int unitMb, out int current);
        selectedVram = vramOptions.Length > 0 ? Px13VramAllocation.GetSelection(vramOptions, current) : -1;

        panelVram.SuspendLayout();
        comboVram.Items.Clear();
        foreach (int option in vramOptions)
            comboVram.Items.Add(Px13VramAllocation.FormatOption(option, unitMb));
        comboVram.SelectedIndex = Array.IndexOf(vramOptions, selectedVram);
        UpdateVramApplyButton();

        bool restartPending = selectedVram != current && comboVram.SelectedIndex >= 0;
        labelVramStatus.Text = vramOptions.Contains(current)
            ? string.Format(Strings.VramRestartPending, Px13VramAllocation.FormatOption(current, unitMb))
            : Strings.AlertAPUMemoryRestart;
        labelVramStatus.Visible = restartPending;
        panelVram.Visible = vramOptions.Length > 0;
        panelVram.ResumeLayout();

        extraForm?.RefreshPx13VramSelection(selectedVram);
    }

    private void UpdateVramApplyButton()
    {
        int index = comboVram.SelectedIndex;
        buttonVramApply.Enabled = index >= 0 && index < vramOptions.Length && vramOptions[index] != selectedVram;
    }

    internal void ApplyVramAllocation(int option, IWin32Window owner)
    {
        bool accepted = Px13VramAllocation.TrySet(option, out bool restartRequired);
        RefreshVramAllocation();
        if (!accepted)
        {
            MessageBox.Show(owner, Strings.VramApplyFailed, Strings.APUMemory, MessageBoxButtons.OK, MessageBoxIcon.Error);
            return;
        }

        if (restartRequired &&
            MessageBox.Show(owner, Strings.AlertAPUMemoryRestart, Strings.AlertAPUMemoryRestartTitle,
                MessageBoxButtons.YesNo, MessageBoxIcon.Question, MessageBoxDefaultButton.Button2) == DialogResult.Yes)
        {
            Process.Start("shutdown", "/r /t 0");
        }
    }
}
