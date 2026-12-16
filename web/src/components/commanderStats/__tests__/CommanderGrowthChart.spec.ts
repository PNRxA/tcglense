import { describe, expect, it } from 'vitest'
import { mount } from '@vue/test-utils'
import CommanderGrowthChart from '../CommanderGrowthChart.vue'

describe('CommanderGrowthChart', () => {
  const years = [2018, 2019, 2020, 2021]

  it('draws a labelled column per year, filled only where commanders arrived', () => {
    const wrapper = mount(CommanderGrowthChart, { props: { years, counts: [2, 0, 4, 1] } })
    const columns = wrapper.findAll('[role="img"]')
    expect(columns.map((c) => c.attributes('aria-label'))).toEqual([
      '2018: 2 new commanders',
      '2019: 0 new commanders',
      '2020: 4 new commanders',
      '2021: 1 new commander',
    ])
    expect(columns[1]!.findAll('div')).toHaveLength(0)
    expect(columns[2]!.find('div').attributes('style')).toContain('height: 100%')
    expect(wrapper.text()).toContain('7 commanders dated')
    expect(wrapper.text()).toContain('busiest year 2020 (+4)')
  })

  it('labels the first and last years and each decade only', () => {
    const wrapper = mount(CommanderGrowthChart, { props: { years, counts: [1, 1, 1, 1] } })
    const labels = wrapper
      .findAll('[aria-hidden="true"] span')
      .map((s) => s.text())
      .filter(Boolean)
    expect(labels).toEqual(['2018', '2020', '2021'])
  })

  it('says nothing about a busiest year when nothing arrived', () => {
    const wrapper = mount(CommanderGrowthChart, { props: { years, counts: [0, 0, 0, 0] } })
    expect(wrapper.text()).toContain('0 commanders dated')
    expect(wrapper.text()).not.toContain('busiest')
  })
})
