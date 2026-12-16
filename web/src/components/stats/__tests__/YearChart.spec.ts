import { describe, expect, it } from 'vitest'
import { mount } from '@vue/test-utils'
import YearChart from '@/components/stats/YearChart.vue'
import { formatCount } from '@/lib/almanac'

// The hand-drawn year chart's tooltip: in the `share` kind the values are raw counts, the
// chart normalises each year and prints the count in brackets beside the share.
describe('YearChart', () => {
  it('reads a share year as each series’ percent with its count beside it', async () => {
    const wrapper = mount(YearChart, {
      props: {
        span: [2020],
        series: [
          { key: 'white', label: 'White', color: '#fff', values: [3] },
          { key: 'blue', label: 'Blue', color: '#00f', values: [1] },
        ],
        kind: 'share',
        format: formatCount,
        label: 'Colour share',
      },
    })
    // jsdom has no PointerEvent; a MouseEvent of that type carries the `clientX` the handler reads.
    wrapper.find('svg').element.dispatchEvent(new MouseEvent('pointermove', { clientX: 100 }))
    await wrapper.vm.$nextTick()
    const tooltip = wrapper.find('.bg-popover')
    expect(tooltip.text()).toContain('2020')
    expect(tooltip.text()).toContain('White75% (3)')
    expect(tooltip.text()).toContain('Blue25% (1)')
    // A share chart has no stacked total line.
    expect(tooltip.text()).not.toContain('Total')
  })
})
