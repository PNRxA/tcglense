// Copy package.json's version into the Xcode project. Android's Gradle build reads package.json
// itself; Xcode can't, and MIN_APP_VERSION is compared against what the app reports. Run by
// `npm run cap:sync`. Apple only accepts numbers, so a pre-release (0.38.0-rc.1) loses its suffix.
import { readFileSync, writeFileSync } from 'node:fs'

const read = (path) => readFileSync(new URL(path, import.meta.url), 'utf8')
const project = '../ios/App/App.xcodeproj/project.pbxproj'
const version = JSON.parse(read('../package.json')).version.split('-')[0]

const before = read(project)
const after = before.replace(/MARKETING_VERSION = [^;]+;/g, `MARKETING_VERSION = ${version};`)
if (after !== before) writeFileSync(new URL(project, import.meta.url), after)
