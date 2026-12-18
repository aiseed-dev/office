# Type every formula of <Root>\in\cases.tsv into Excel, calculate, and write
# the answers to <Root>\out\kansu.tsv (one line per case: index TAB kind TAB value).
#
# tools/winvm_pdf.py's helpers copy this into the Windows VM and run it as the
# signed-in user (a scheduled task); see test/function_oracle.py --winvm.
# Excel types the formulas itself (Range.Formula), so a function that needs the
# _xlfn. prefix in a file (T.TEST ...) needs nothing here.
#
# cases.tsv is UTF-8, one case per line: name TAB formula (the formula starts
# with =). kind is one of: number, text, bool, error, empty. An error is given
# as Excel's text (#N/A ...). With -Date1904 the workbook uses the 1904 date system. Numbers are written with 17 significant digits
# ("R"), so nothing is lost on the way back.
param([string]$Root = 'C:\owcmp', [switch]$Date1904)

$in = Join-Path $Root 'in'
$out = Join-Path $Root 'out'
$log = Join-Path $Root 'log.txt'
New-Item -ItemType Directory -Force $out | Out-Null
Remove-Item -Force -ErrorAction SilentlyContinue (Join-Path $Root 'done.txt')
Set-Content -Encoding UTF8 $log ('start ' + (Get-Date -Format s))
function Log($s) { Add-Content -Encoding UTF8 $log ((Get-Date -Format HH:mm:ss) + ' ' + $s) }

$errors = @{
  -2146826281 = '#DIV/0!'; -2146826246 = '#N/A'; -2146826259 = '#NAME?'; -2146826288 = '#NULL!'
  -2146826252 = '#NUM!'; -2146826265 = '#REF!'; -2146826273 = '#VALUE!'; -2146826233 = '#GETTING_DATA'
  -2146826240 = '#SPILL!'; -2146826238 = '#CALC!'
}
$inv = [Globalization.CultureInfo]::InvariantCulture

$lines = @(Get-Content -Encoding UTF8 (Join-Path $in 'cases.tsv'))
$excel = New-Object -ComObject Excel.Application
try {
  $excel.DisplayAlerts = $false
  $excel.Visible = $false
  Log ('Excel ' + $excel.Version + ' build ' + $excel.Build)
  Set-Content -Encoding UTF8 (Join-Path $out 'version.txt') ('Excel ' + $excel.Version + ' build ' + $excel.Build)
  $wb = $excel.Workbooks.Add()
  if ($Date1904) { $wb.Date1904 = $true }
  $ws = $wb.Worksheets.Item(1)
  $result = New-Object System.Collections.Generic.List[string]
  $refused = @{}
  for ($i = 0; $i -lt $lines.Count; $i++) {
    $f = ($lines[$i] -split "`t", 2)[1]
    $cell = $ws.Cells.Item($i + 1, 1)
    try {
      $cell.Formula = [string]$f
    } catch {
      $refused[$i] = $true; Log ('formula refused ' + $i + ' ' + $f); continue
    }
  }
  $excel.CalculateFull()
  for ($i = 0; $i -lt $lines.Count; $i++) {
    # Excel did not accept the formula text (for example too few arguments): no answer, as before
    if ($refused[$i]) { $result.Add(("{0}`tempty`t" -f $i)); continue }
    $v = $ws.Cells.Item($i + 1, 1).Value2
    if ($v -is [double]) { $r = "{0}`tnumber`t{1}" -f $i, $v.ToString('R', $inv) }
    elseif ($v -is [bool]) { $r = "{0}`tbool`t{1}" -f $i, $(if ($v) { 'TRUE' } else { 'FALSE' }) }
    elseif ($v -is [string]) { $r = "{0}`ttext`t{1}" -f $i, $v }
    elseif ($v -is [int]) {
      $e = $errors[[int]$v]
      if ($e) { $r = "{0}`terror`t{1}" -f $i, $e } else { $r = "{0}`tnumber`t{1}" -f $i, $v }
    }
    elseif ($v -eq $null) { $r = "{0}`tempty`t" -f $i }
    else { $r = "{0}`ttext`t{1}" -f $i, [string]$v }
    $result.Add($r)
  }
  Set-Content -Encoding UTF8 (Join-Path $out 'kansu.tsv') $result
  $wb.Close($false)
  Log ('ok ' + $lines.Count)
} catch {
  Log ('fail ' + $_.Exception.Message)
} finally {
  $excel.Quit()
  [void][Runtime.InteropServices.Marshal]::ReleaseComObject($excel)
}
Log 'end'
Set-Content (Join-Path $Root 'done.txt') 'done'
