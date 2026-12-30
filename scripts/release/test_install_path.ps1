# Exercise PATH persistence against a disposable key, never the user's Environment key.
$ErrorActionPreference = 'Stop'
$tokens = $null
$errors = $null
$installer = [System.Management.Automation.Language.Parser]::ParseFile(
    (Join-Path $PSScriptRoot 'install.ps1'), [ref] $tokens, [ref] $errors)
if ($errors) { throw ($errors -join "`n") }
# Use the actual script param block to exercise the published invocation form
# without performing any download, installation, or registry mutation.
$attributes = $installer.ParamBlock.Attributes | ForEach-Object { $_.Extent.Text }
$paramBlock = (@($attributes) + $installer.ParamBlock.Extent.Text) -join "`n"
$binding = [scriptblock]::Create($paramBlock + @'

[pscustomobject]@{ Source = $Source; BaseUrl = $BaseUrl; Version = $Version;
    AutoUpgrade = [bool] $AutoUpgrade; NoModifyPath = [bool] $NoModifyPath; NoDaemon = [bool] $NoDaemon }
'@)
$cdn = & $binding -Source cdn -AutoUpgrade
$mirror = & $binding -BaseUrl 'https://updates.example/cli' -Version 'v0.10.2' -NoModifyPath -NoDaemon
if ($cdn.Source -cne 'cdn' -or -not $cdn.AutoUpgrade -or
    $mirror.BaseUrl -cne 'https://updates.example/cli' -or $mirror.Version -cne 'v0.10.2' -or
    -not $mirror.NoModifyPath -or -not $mirror.NoDaemon -or $mirror.AutoUpgrade) {
    throw 'Installer script block did not bind the named release policy arguments'
}
foreach ($unsupported in 'v0.10.2', '--force', '--no-daemon') {
    try {
        $null = & $binding $unsupported
        throw "Installer unexpectedly accepted positional argument: $unsupported"
    } catch [System.Management.Automation.ParameterBindingException] {
        # Unsupported arguments must fail before the installer body runs.
    }
}
Write-Host 'PowerShell installer policy arguments verified'

foreach ($definition in $installer.FindAll({
    param($node)
    $node -is [System.Management.Automation.Language.FunctionDefinitionAst] -and
        $node.Name -in 'Test-PathEntry', 'Add-PathEntry', 'Add-UserPath', 'Update-Path'
}, $false)) {
    . ([scriptblock]::Create($definition.Extent.Text))
}

$binDir = "C:\Programs;with 'quotes'\OwlSpace"
$executable = "$binDir\owlspace.exe"
$modifyPath = $true
$before = $env:Path
$persisted = $false
function Update-UserPath { $script:persisted = $true }
$warning = Update-Path 3>&1
if ($env:Path -cne $before -or $persisted -or
    $warning.Message -cnotlike "*PATH separator ';'*" -or
    $warning.Message -cnotlike "*Run: & 'C:\Programs;with ''quotes''\OwlSpace\owlspace.exe'") {
    throw 'A semicolon in the install path must skip both PATH updates and print a quoted command'
}
Write-Host 'Windows PATH separator guard verified'
if ([Environment]::OSVersion.Platform -ne [PlatformID]::Win32NT) { return }

$directory = 'C:\Programs with spaces\OwlSpace'
$name = "Software\OwlSpace-PathFixture-$([Guid]::NewGuid())"
$key = [Microsoft.Win32.Registry]::CurrentUser.CreateSubKey($name)
$unexpanded = [Microsoft.Win32.RegistryValueOptions]::DoNotExpandEnvironmentNames
$string = [Microsoft.Win32.RegistryValueKind]::String
$expand = [Microsoft.Win32.RegistryValueKind]::ExpandString
try {
    if (-not (Add-UserPath $key $directory) -or $key.GetValue('Path') -cne $directory) {
        throw 'A missing PATH must become exactly the installer directory'
    }
    $key.SetValue('Path', '', $string)
    if (-not (Add-UserPath $key $directory) -or $key.GetValue('Path') -cne $directory) {
        throw 'An empty PATH must not gain an empty entry'
    }
    $original = '%SystemRoot%\System32;C:\Other'
    $key.SetValue('Path', $original, $expand)
    if (-not (Add-UserPath $key $directory) -or
        $key.GetValueKind('Path') -ne $expand -or
        $key.GetValue('Path', $null, $unexpanded) -cne "$original;$directory") {
        throw 'An expandable PATH must retain its raw values, order, and registry kind'
    }
    $existing = '%SystemRoot%\System32;c:\PROGRAMS WITH SPACES\OWLSPACE\'
    $key.SetValue('Path', $existing, $expand)
    if ((Add-UserPath $key $directory) -or $key.GetValue('Path', $null, $unexpanded) -cne $existing) {
        throw 'PATH entries must deduplicate case and trailing backslashes'
    }
    $existing = '%SystemDrive%\Programs with spaces\OwlSpace'
    $key.SetValue('Path', $existing, $expand)
    if ((Add-UserPath $key "$env:SystemDrive\Programs with spaces\OwlSpace") -or
        $key.GetValue('Path', $null, $unexpanded) -cne $existing) {
        throw 'An entry that expands to the installer directory must not be duplicated'
    }
} finally {
    $key.Dispose()
    [Microsoft.Win32.Registry]::CurrentUser.DeleteSubKey($name)
}
Write-Host 'Windows PATH verified'
