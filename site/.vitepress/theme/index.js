import DefaultTheme from 'vitepress/theme'
import './custom.css'
import BandwidthExplorer from './components/BandwidthExplorer.vue'
import BenchmarkDashboard from './components/BenchmarkDashboard.vue'
import MigrationVisualizer from './components/MigrationVisualizer.vue'

export default {
  extends: DefaultTheme,
  enhanceApp({ app }) {
    app.component('MigrationVisualizer', MigrationVisualizer)
    app.component('BandwidthExplorer', BandwidthExplorer)
    app.component('BenchmarkDashboard', BenchmarkDashboard)
  }
}
