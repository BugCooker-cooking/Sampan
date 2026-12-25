# Session only: leave the user's PowerShell profile and existing commands intact.
[Console]::InputEncoding = [Console]::OutputEncoding = $OutputEncoding = [Text.UTF8Encoding]::new($false)
if (!(Get-Command ll -ErrorAction Ignore)) { Set-Alias ll Get-ChildItem }
if (!(Get-Command which -ErrorAction Ignore)) { Set-Alias which Get-Command }
if (!(Get-Command grep -ErrorAction Ignore)) { Set-Alias grep Select-String }
if (Get-Module -ListAvailable PSReadLine) {
    Import-Module PSReadLine -ErrorAction SilentlyContinue
    if (Get-Module PSReadLine) {
        Set-PSReadLineKeyHandler -Key Tab -Function MenuComplete
        Set-PSReadLineKeyHandler -Key UpArrow -Function HistorySearchBackward
        Set-PSReadLineKeyHandler -Key DownArrow -Function HistorySearchForward
        if ((Get-Command Set-PSReadLineOption).Parameters.ContainsKey('Colors')) {
            Set-PSReadLineOption -Colors @{ Command='Cyan'; Parameter='Blue'; String='Green'; Variable='Magenta'; Number='Yellow'; Error='Red' }
        }
    }
}
