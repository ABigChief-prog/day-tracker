# Publishes the built web\ folder to GitHub Pages (gh-pages branch).
# Usage: .\build.ps1 -Test; git add -A; git commit -m "..."; .\deploy.ps1
$ErrorActionPreference = 'Continue'
Set-Location $PSScriptRoot
if (git status --porcelain web) { throw 'Commit your changes in web\ first (git add -A; git commit -m "...")' }
git push origin main
$split = git subtree split --prefix web main
git push origin "${split}:refs/heads/gh-pages" --force
if ($LASTEXITCODE -eq 0) { Write-Host 'Deployed. Live in about a minute at https://abigchief-prog.github.io/day-tracker/' -ForegroundColor Green }
