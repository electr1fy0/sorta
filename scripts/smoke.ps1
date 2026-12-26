# The Windows part of smoke.sh: puts a file back from the window at the system tray icon, and pauses
# watching there.
param([string]$downloads)
$ErrorActionPreference = "Stop"
Add-Type -AssemblyName UIAutomationClient, UIAutomationTypes, System.Windows.Forms, System.Drawing
Add-Type -Name Mouse -Namespace Smoke -MemberDefinition @'
[DllImport("user32.dll")] public static extern bool SetProcessDPIAware();
[DllImport("user32.dll")] public static extern bool SetCursorPos(int x, int y);
[DllImport("user32.dll")] public static extern void mouse_event(uint kind, uint x, uint y, uint data, int extra);
'@
[void][Smoke.Mouse]::SetProcessDPIAware()

function Find($name) {
  $all = [Windows.Automation.AutomationElement]::RootElement.FindAll("Descendants", [Windows.Automation.Condition]::TrueCondition)
  foreach ($part in $all) { if ($part.Current.Name -like $name) { return $part } }
}

function Click($part, $kinds = (2, 4)) {
  $box = $part.Current.BoundingRectangle
  [void][Smoke.Mouse]::SetCursorPos($box.X + $box.Width / 2, $box.Y + $box.Height / 2)
  foreach ($kind in $kinds) { Start-Sleep -Milliseconds 100; [Smoke.Mouse]::mouse_event($kind, 0, 0, 0, 0) }
  Start-Sleep 3
}

function Picture($name) {
  $area = [Windows.Forms.SystemInformation]::VirtualScreen
  $image = New-Object Drawing.Bitmap $area.Width, $area.Height
  [Drawing.Graphics]::FromImage($image).CopyFromScreen($area.Location, [Drawing.Point]::Empty, $area.Size)
  $image.Save("$pwd/dist/$name.png")
}

Click (Find "Show Hidden Icons*")
Click (Find "Sorta is watching*")
Picture "today"
$undo = Find "Undo Bill.pdf"
if (-not $undo) { throw "the list of today's files didn't open" }
Click $undo
if (-not (Test-Path "$downloads/Bill.pdf")) { throw "the system tray didn't put the file back" }
# The other button opens a menu, as it does on other icons there.
Click (Find "Show Hidden Icons*")
Click (Find "Sorta is watching*") (8, 16)
Picture "menu"
if (-not (Find "Quit Sorta")) { throw "a right click didn't open the menu" }
[Windows.Forms.SendKeys]::SendWait("{ESC}")
Start-Sleep 1
# The icons that were hidden may still be out. A click in an empty corner puts them away, so that the next one opens them.
[void][Smoke.Mouse]::SetCursorPos([Windows.Forms.SystemInformation]::VirtualScreen.Width - 5, 5)
foreach ($kind in (2, 4)) { Start-Sleep -Milliseconds 100; [Smoke.Mouse]::mouse_event($kind, 0, 0, 0, 0) }
Start-Sleep 2
Click (Find "Show Hidden Icons*")
Click (Find "Sorta is watching*")
Picture "screen"
$switch = Find "Watch your folders"
if (-not $switch) { throw "a click didn't open the list" }
Click $switch

# The app must still run after this, which smoke.sh checks.
Click (Find "Open Sorta")
Picture "window"
[Windows.Forms.SendKeys]::SendWait("^w")
Start-Sleep 3
if (Find "Add folder*") { throw "Ctrl+W didn't close the window" }
