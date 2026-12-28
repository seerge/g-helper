using System;
namespace GHelper.Input;
internal sealed class LuxGate
{
    internal bool On;
    internal int Count;
    internal static float Off(float limit) => limit + Math.Max(0.25f, limit * 0.10f);
    internal bool Observe(float lux, float limit)
    {
        if (!float.IsFinite(lux) || lux < 0 || (On ? lux < Off(limit) : lux >= limit))
        { Count=0; return false; }
        if (++Count < (On ? 5 : 3)) return false;
        Count=0;
        On=!On;
        return true;
    }
}
