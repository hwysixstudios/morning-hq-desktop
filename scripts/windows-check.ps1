$ErrorActionPreference = 'Stop'
New-Item -ItemType Directory -Force check | Out-Null
Add-Type -AssemblyName System.Windows.Forms, System.Drawing
Add-Type @'
using System; using System.Runtime.InteropServices;
public static class W {
  public struct RECT { public int L, T, R, B; }
  [DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern IntPtr FindWindow(string c, string t);
  [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out RECT r);
  [DllImport("user32.dll")] public static extern bool ShowWindow(IntPtr h, int n);
  [DllImport("user32.dll")] public static extern bool PostMessage(IntPtr h, uint m, IntPtr w, IntPtr l);
  [DllImport("user32.dll")] public static extern bool IsIconic(IntPtr h);
  [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr h);
  [DllImport("user32.dll")] public static extern bool SetProcessDPIAware();
  [DllImport("user32.dll")] public static extern void keybd_event(byte k, byte s, uint f, UIntPtr e);
}
'@
[W]::SetProcessDPIAware() | Out-Null
$script:bad = 0
function Check($name, $ok, $info) { "$(if ($ok) {'PASS'} else {'FAIL'})  $name  $info"; if (-not $ok) { $script:bad++ } }
function Shot($name) {
  $b = [Windows.Forms.Screen]::PrimaryScreen.Bounds
  $i = New-Object Drawing.Bitmap $b.Width, $b.Height
  [Drawing.Graphics]::FromImage($i).CopyFromScreen($b.Location, [Drawing.Point]::Empty, $b.Size)
  $i.Save("$PWD/check/$name.png")
}
function Rect { $h = [W]::FindWindow([NullString]::Value, 'Morning HQ'); $r = New-Object W+RECT; [W]::GetWindowRect($h, [ref]$r) | Out-Null; $r }
$screen = [Windows.Forms.Screen]::PrimaryScreen.Bounds
function IsFull($r) { $r.L -eq 0 -and $r.T -eq 0 -and $r.R -eq $screen.Width -and $r.B -eq $screen.Height }

# 1. Opened by hand: a normal window, and it registers itself to open at login.
Start-Process "src-tauri/target/release/morning-hq.exe"
Start-Sleep 20
Shot 'opened-by-hand'
$run = (Get-ItemProperty 'HKCU:\SOFTWARE\Microsoft\Windows\CurrentVersion\Run', 'HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\Run' -ErrorAction SilentlyContinue).'Morning HQ' | Select-Object -First 1
Check 'registered to open at login' ($run -like '*--at-login*') $run
$r = Rect
Check 'normal launch is not full screen' ($r.R -gt 0 -and -not (IsFull $r)) "$($r.L),$($r.T) $($r.R)x$($r.B) on $($screen.Width)x$($screen.Height)"
Stop-Process -Name morning-hq -Force; Start-Sleep 3

# 2. Started with the exact command Windows runs at login.
cmd /c "start `"`" $run"
Start-Sleep 20
Shot 'at-login'
$r = Rect
Check 'login launch opens, not full screen' ($r.R -gt 0 -and -not (IsFull $r)) "$($r.L),$($r.T) $($r.R)x$($r.B) on $($screen.Width)x$($screen.Height)"

# 3. Ctrl+Shift+Space brings it back after minimizing, and after closing with the X (which hides it).
foreach ($mode in 'minimized', 'closed') {
  $h = [W]::FindWindow([NullString]::Value, 'Morning HQ')
  if ($mode -eq 'minimized') { [W]::ShowWindow($h, 6) | Out-Null } else { [W]::PostMessage($h, 0x10, [IntPtr]::Zero, [IntPtr]::Zero) | Out-Null }
  Start-Sleep 2
  Check "it is $mode" ([W]::IsIconic($h) -or -not [W]::IsWindowVisible($h)) ''
  foreach ($k in 0x11, 0x10, 0x20) { [W]::keybd_event($k, 0, 0, [UIntPtr]::Zero) }
  foreach ($k in 0x20, 0x10, 0x11) { [W]::keybd_event($k, 0, 2, [UIntPtr]::Zero) }
  Start-Sleep 3
  Check "shortcut brings it back (from $mode)" ([W]::IsWindowVisible($h) -and -not [W]::IsIconic($h)) ''
}
Get-ChildItem "$env:LOCALAPPDATA\com.ek.morninghq\logs" -ErrorAction SilentlyContinue | Get-Content
exit $script:bad
