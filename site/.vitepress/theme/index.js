import DefaultTheme from 'vitepress/theme'
import './custom.css'
import BandwidthExplorer from './components/BandwidthExplorer.vue'
import MigrationVisualizer from './components/MigrationVisualizer.vue'

export default {
  extends: DefaultTheme,
  enhanceApp({ app }) {
    app.component('MigrationVisualizer', MigrationVisualizer)
    app.component('BandwidthExplorer', BandwidthExplorer)
  }
}
