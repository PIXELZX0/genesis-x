/** Widgets drawn faintly on the empty Widgets page, from design/widgets/samples.json. */
import type { WidgetLayout } from './Widget'

export const SAMPLES: { layout: WidgetLayout; data: Record<string, unknown> }[] = [
  {
    "layout": {
      "families": [
        "small",
        "circular",
        "inline"
      ],
      "tint": "#F59E0B",
      "body": {
        "type": "vstack",
        "children": [
          {
            "type": "hstack",
            "spacing": 6,
            "children": [
              {
                "type": "icon",
                "name": "rocket",
                "size": 14,
                "color": "accent"
              },
              {
                "type": "text",
                "text": "{{title}}",
                "style": "footnote",
                "weight": "semibold",
                "color": "accent"
              }
            ]
          },
          {
            "type": "spacer"
          },
          {
            "type": "text",
            "text": "{{days}}",
            "style": "number"
          },
          {
            "type": "text",
            "text": "days to go",
            "style": "footnote",
            "color": "secondary"
          },
          {
            "type": "spacer",
            "size": 6
          },
          {
            "type": "progress",
            "value": "{{done}}",
            "color": "accent"
          }
        ]
      },
      "circular": {
        "type": "gauge",
        "value": "{{done}}",
        "label": "{{days}}d",
        "color": "accent"
      },
      "inline": {
        "type": "hstack",
        "spacing": 4,
        "children": [
          {
            "type": "icon",
            "name": "rocket"
          },
          {
            "type": "text",
            "text": "{{title}} in {{days}} days"
          }
        ]
      }
    },
    "data": {
      "title": "Genesis X 2.0",
      "days": 12,
      "done": 0.64
    }
  },
  {
    "layout": {
      "families": [
        "small",
        "medium"
      ],
      "background": {
        "gradient": [
          "#1E3A5F",
          "#0E1726"
        ]
      },
      "tint": "#7DB4FF",
      "body": {
        "type": "vstack",
        "spacing": 2,
        "children": [
          {
            "type": "hstack",
            "spacing": 6,
            "children": [
              {
                "type": "text",
                "text": "{{city}}",
                "style": "headline"
              },
              {
                "type": "icon",
                "name": "pin",
                "size": 11,
                "color": "secondary"
              }
            ]
          },
          {
            "type": "text",
            "text": "{{temp}}°",
            "style": "large"
          },
          {
            "type": "spacer"
          },
          {
            "type": "icon",
            "name": "{{icon}}",
            "size": 18,
            "color": "yellow"
          },
          {
            "type": "text",
            "text": "{{summary}}",
            "style": "footnote",
            "weight": "medium"
          },
          {
            "type": "text",
            "text": "H:{{high}}°  L:{{low}}°",
            "style": "footnote",
            "color": "secondary"
          }
        ]
      },
      "medium": {
        "type": "hstack",
        "spacing": 16,
        "children": [
          {
            "type": "vstack",
            "spacing": 2,
            "children": [
              {
                "type": "text",
                "text": "{{city}}",
                "style": "headline"
              },
              {
                "type": "text",
                "text": "{{temp}}°",
                "style": "large"
              },
              {
                "type": "spacer"
              },
              {
                "type": "icon",
                "name": "{{icon}}",
                "size": 18,
                "color": "yellow"
              },
              {
                "type": "text",
                "text": "{{summary}}",
                "style": "footnote",
                "weight": "medium"
              },
              {
                "type": "text",
                "text": "H:{{high}}°  L:{{low}}°",
                "style": "footnote",
                "color": "secondary"
              }
            ]
          },
          {
            "type": "vstack",
            "grow": true,
            "spacing": 6,
            "children": [
              {
                "type": "text",
                "text": "Next 12 hours",
                "style": "caption",
                "color": "secondary"
              },
              {
                "type": "chart",
                "values": "{{hourly}}",
                "kind": "line",
                "color": "accent",
                "height": 64
              },
              {
                "type": "spacer"
              },
              {
                "type": "hstack",
                "children": [
                  {
                    "type": "text",
                    "text": "Rain {{rain}}",
                    "style": "caption",
                    "color": "secondary"
                  },
                  {
                    "type": "spacer"
                  },
                  {
                    "type": "date",
                    "at": "{{updated}}",
                    "format": "time",
                    "style": "caption",
                    "color": "tertiary"
                  }
                ]
              }
            ]
          }
        ]
      }
    },
    "data": {
      "city": "Seoul",
      "temp": 21,
      "icon": "cloud_sun",
      "summary": "Partly cloudy",
      "high": 24,
      "low": 15,
      "hourly": [
        19,
        20,
        21,
        23,
        24,
        24,
        23,
        21,
        19,
        18,
        17,
        16
      ],
      "rain": "10%",
      "updated": "2026-12-18T09:30:00+09:00"
    }
  },
  {
    "layout": {
      "families": [
        "small"
      ],
      "body": {
        "type": "vstack",
        "spacing": 2,
        "children": [
          {
            "type": "hstack",
            "spacing": 6,
            "children": [
              {
                "type": "icon",
                "name": "bitcoin",
                "size": 15,
                "color": "orange"
              },
              {
                "type": "text",
                "text": "BTC",
                "style": "footnote",
                "weight": "semibold"
              },
              {
                "type": "spacer"
              },
              {
                "type": "icon",
                "name": "{{trend}}",
                "size": 13,
                "color": "{{trend_color}}"
              }
            ]
          },
          {
            "type": "spacer"
          },
          {
            "type": "text",
            "text": "{{price}}",
            "style": "title",
            "mono": true
          },
          {
            "type": "text",
            "text": "{{change}} today",
            "style": "caption",
            "color": "{{trend_color}}"
          },
          {
            "type": "spacer",
            "size": 8
          },
          {
            "type": "chart",
            "values": "{{day}}",
            "kind": "line",
            "color": "{{trend_color}}",
            "height": 36
          }
        ]
      }
    },
    "data": {
      "price": "$98,412",
      "change": "+2.4%",
      "trend": "trend_up",
      "trend_color": "green",
      "day": [
        95.1,
        95.4,
        95.0,
        96.2,
        96.0,
        96.8,
        97.1,
        96.9,
        97.6,
        98.0,
        97.8,
        98.4
      ]
    }
  }
]
