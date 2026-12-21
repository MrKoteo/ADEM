$EXCLUDE = @("target", ".git", "assets/textures/items", "saves")

$COMPACT_MODE = $false
$AUTO_CLOSE = $false

if ($COMPACT_MODE) {
    $_a = "   "
    $_b = "│ "
    $_c = "└──"
    $_d = "├──"
} else {
    $_a = "    "
    $_b = "│   "
    $_c = "└───"
    $_d = "├───"
}

function Show-Tree {
    param(
        [string]$Path,
        [string]$Root,
        [string]$Prefix = ""
    )

    $items = @(Get-ChildItem -LiteralPath $Path | Sort-Object -Property @{ Expression = { -not $_.PSIsContainer } }, Name)

    for ($index = 0; $index -lt $items.Count; $index++) {
        $item = $items[$index]
        $last = $index -eq ($items.Count - 1)
        $branch = if ($last) { $_c } else { $_d }

        $relativePath = [System.IO.Path]::GetRelativePath($Root, $item.FullName).Replace("\", "/")
        $excluded = $item.PSIsContainer -and $EXCLUDE -contains $relativePath

        Write-Output "$Prefix$branch$($item.Name)"

        $childPrefix = $Prefix + $(if ($last) { $_a } else { $_b })
        if ($excluded) {
            Write-Output "$childPrefix$_c <...>"
        } elseif ($item.PSIsContainer) {
            Show-Tree -Path $item.FullName -Root $Root -Prefix $childPrefix
        }
    }
}

$root = (Get-Location).Path
Show-Tree -Path $root -Root $root

if ($AUTO_CLOSE) { Start-Sleep -Seconds 60 } 
else { Read-Host | Out-Null }
