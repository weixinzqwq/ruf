[CmdletBinding()]
param(
    [Parameter(Mandatory)]
    [ValidateSet('plan-a', 'plan-a-scene', 'plan-b')]
    [string]$Mode
)

$ErrorActionPreference = 'Stop'
$root = (Resolve-Path -LiteralPath (Join-Path $PSScriptRoot '../../..')).Path
$stage = Join-Path $root 'build/spine-backview/6592'
if ($Mode -eq 'plan-a') { $stage = Join-Path $stage 'plan_a' }
elseif ($Mode -eq 'plan-a-scene') { $stage = Join-Path $stage 'plan_a_scene' }
$source = Join-Path $stage 'fight-5512'
$target = Join-Path $root 'dist/aola-wx/aola-data/h5-spine-cache/fight-5512'
$stems = 'pet5512', 'pet5547'
$suffixes = @('.png')
if ($Mode -eq 'plan-b') { $suffixes += '_back.png' }
elseif ($Mode -eq 'plan-a-scene') { $suffixes += '_scene.png' }
$suffixes += '.atlas', '.json'

# Verify both bundles before changing either installed model.
foreach ($stem in $stems) {
    foreach ($suffix in $suffixes) {
        $file = Join-Path $source "$stem/$stem$suffix"
        if (!(Test-Path -LiteralPath $file -PathType Leaf)) { throw "Missing staged file: $file" }
    }
}
foreach ($stem in $stems) {
    $directory = Join-Path $target $stem
    [void][IO.Directory]::CreateDirectory($directory)
    foreach ($suffix in $suffixes) {
        Copy-Item -LiteralPath (Join-Path $source "$stem/$stem$suffix") -Destination $directory -Force
    }
    foreach ($extra in '_back.png', '_scene.png') {
        if ($suffixes -notcontains $extra) {
            $stale = Join-Path $directory ("${stem}${extra}")
            if (Test-Path -LiteralPath $stale -PathType Leaf) {
                Remove-Item -LiteralPath $stale
            }
        }
    }
}
Write-Output "Installed $Mode for pet5512 and pet5547 in $target"
