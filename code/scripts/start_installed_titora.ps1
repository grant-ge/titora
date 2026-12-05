# Run a Titora acceptance scenario through the registered package entry point.
$ErrorActionPreference = 'Stop'
Add-Type -TypeDefinition @'
using System;
using System.Diagnostics;
using System.Runtime.InteropServices;

public static class TitoraPackageTest {
    [ComImport, Guid("45BA127D-10A8-46EA-8AB7-56EA9078943C")]
    private class ActivationManager {}

    [ComImport, Guid("2E941141-7F97-4756-BA1D-9DECDE894A3D"),
     InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    private interface IApplicationActivationManager {
        void ActivateApplication([MarshalAs(UnmanagedType.LPWStr)] string appId,
                                 [MarshalAs(UnmanagedType.LPWStr)] string arguments,
                                 uint options, out uint processId);
    }

    public static uint Run(string appId, string arguments, string expectedExe) {
        var manager = (IApplicationActivationManager)new ActivationManager();
        uint pid;
        try {
            manager.ActivateApplication(appId, arguments, 0, out pid);
        } finally {
            Marshal.FinalReleaseComObject(manager);
        }
        // A completed scenario without a witnessed process image cannot establish
        // which installed build wrote the outputs. Report that run as inconclusive.
        using (var process = Process.GetProcessById((int)pid)) {
            if (!String.Equals(process.MainModule.FileName, expectedExe, StringComparison.OrdinalIgnoreCase))
                throw new System.IO.InvalidDataException("Windows launched a different installation.");
            if (!process.WaitForExit(120000))
                throw new TimeoutException("Titora did not finish the acceptance scenario.");
            if (process.ExitCode != 0)
                throw new InvalidOperationException("Titora exited with code " + process.ExitCode);
        }
        return pid;
    }
}
'@
[TitoraPackageTest]::Run($env:DOCONE_TEST_APP_ID, $env:DOCONE_TEST_ARGUMENTS, $env:DOCONE_TEST_EXE)
