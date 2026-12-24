# The Windows part of smoke.sh: puts a file back from the window at the system tray icon, pauses
# watching there, pins the window and drags a file from Explorer onto it.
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
Click (Find "Show Hidden Icons*")
Click (Find "Sorta is watching*") (8, 16)
Picture "screen"
$switch = Find "Watch your folders"
if (-not $switch) { throw "a right click didn't open the list" }
Click $switch

# Pinned, the window stays while something else is clicked, and takes a file that is dragged to it.
$pin = Find "Keep open*"
if (-not $pin) { throw "the list has no pin" }
Click $pin
$work = [IO.Path]::GetFullPath("$downloads/../Work")
[void](New-Item -ItemType Directory $work)
Set-Content "$work/Plan.pdf" "plan"
Start-Process explorer.exe $work
Start-Sleep 8
$isFile = New-Object Windows.Automation.PropertyCondition ([Windows.Automation.AutomationElement]::ControlTypeProperty), ([Windows.Automation.ControlType]::ListItem)
$file = [Windows.Automation.AutomationElement]::RootElement.FindAll("Descendants", $isFile) |
  Where-Object { $_.Current.Name -like "Plan*" } | Select-Object -First 1
if (-not $file) { Picture "explorer"; throw "Explorer doesn't show the file" }
$list = Find "Today in Sorta"
if (-not $list) { Picture "explorer"; throw "the pinned list closed when another window came up" }
$from = $file.Current.BoundingRectangle
$to = $list.Current.BoundingRectangle
$x = $from.X + 20; $y = $from.Y + $from.Height / 2
[void][Smoke.Mouse]::SetCursorPos($x, $y)
Start-Sleep -Milliseconds 300
[Smoke.Mouse]::mouse_event(2, 0, 0, 0, 0)
Start-Sleep -Milliseconds 500
foreach ($step in 1..40) {
  [void][Smoke.Mouse]::SetCursorPos($x + ($to.X + $to.Width / 2 - $x) * $step / 40, $y + ($to.Y + $to.Height / 2 - $y) * $step / 40)
  # Windows only takes it for a drag when the mouse itself moves.
  [Smoke.Mouse]::mouse_event(1, 0, 0, 0, 0)
  Start-Sleep -Milliseconds 30
}
Start-Sleep 1
[Smoke.Mouse]::mouse_event(4, 0, 0, 0, 0)
Start-Sleep 5
Picture "dropped"
if (-not (Test-Path "$downloads/Documents/Plan.pdf")) { throw "a file dropped on the pinned list wasn't sorted" }
(New-Object -ComObject Shell.Application).Windows() | ForEach-Object { $_.Quit() }
Start-Sleep 2

# The app must still run after this, which smoke.sh checks.
Click (Find "Open Sorta")
[Windows.Forms.SendKeys]::SendWait("^q")
Start-Sleep 3
if (Find "Add folder*") { throw "Ctrl+Q didn't close the window" }
