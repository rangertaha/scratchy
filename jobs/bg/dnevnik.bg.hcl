job "dnevnik.bg" {
  title    = "Dnevnik"
  lang     = "bg"
  schedule = "22 19 * * *"
  domains  = ["www.dnevnik.bg"]
  start_urls = [
    "https://www.dnevnik.bg/rss/",
    "https://www.dnevnik.bg/",
    "https://www.dnevnik.bg/novini/dnes/",
    "https://www.dnevnik.bg/bulgaria/",
    "https://www.dnevnik.bg/sviat/",
  ]

  rule {
    id            = "1qx33q0n32"
    allow         = ["^/rss/$"]
    content_types = ["xml"]
  }

  rule {
    id            = "articles"
    allow         = ["^/[a-z0-9_/-]+/\\d{4}/\\d{2}/\\d{2}/\\d+_[^/?]+/(\\?ref=rss)?$"]
    content_types = ["html"]
    extractors    = ["article", "comment"]
  }

  rule {
    id = "36oj5n54oi"
    allow = [
      "^/$",
      "^/novini/dnes/$",
      "^/(bulgaria|sviat|politika|biznes|evropa|analizi|kultura|sport|zdrave|intervju)/$",
    ]
    content_types = ["html"]
  }

  rule {
    id = "profile"
    allow = [
      "^/(author|authors|people|staff|profile|profiles|journalist|journalists|reporter|reporters|columnist|columnists|team|autor|autora|autores|auteur|auteurs|autore|autori|autoren|yazar|yazarlar|penulis|skribent|forfatter)/[^/?#]+/?$",
    ]
    content_types = ["html"]
    follow        = false
    extractor     = "person"
  }

  extractor "article" {
    extends = "article"

    prop "title" {
      selector {
        kind     = "attr"
        value    = "meta[property='og:title']@content"
        priority = 2
        transform "replace" {
          pattern = "\\s*\\|\\s*Новини от Дневник$"
          with    = ""
        }
      }
      selector {
        kind     = "css"
        value    = "h1.main-headline"
        priority = 1
        transform "trim" {
        }
      }
    }

    prop "description" {
      selector {
        kind     = "attr"
        value    = "meta[property='og:description']@content"
        priority = 3
      }
      selector {
        kind     = "attr"
        value    = "meta[name='description']@content"
        priority = 2
      }
      selector {
        kind     = "jsonld"
        value    = "$..description"
        priority = 1
      }
    }

    prop "body" {
      type = "list(string)"
      selector {
        kind     = "css"
        value    = "div.story-body p"
        priority = 2
        transform "trim" {
        }
      }
      selector {
        kind     = "css"
        value    = "div.story-body"
        priority = 1
        transform "trim" {
        }
      }
    }

    prop "authors" {
      type = "list(string)"
      selector {
        kind     = "css"
        value    = "div.authors .author-name"
        priority = 5
        transform "trim" {
        }
      }
      selector {
        kind     = "jsonld"
        value    = "$..author[*].name"
        priority = 4
      }
      selector {
        kind     = "jsonld"
        value    = "$..author.name"
        priority = 3
      }
      selector {
        kind     = "attr"
        value    = "meta[name='author']@content"
        priority = 2
      }
      selector {
        kind     = "attr"
        value    = "meta[property='article:author']@content"
        priority = 1
      }
    }

    prop "published" {
      type = "date"
      selector {
        kind     = "attr"
        value    = "meta[property='article:published_time']@content"
        priority = 2
        transform "date" {
        }
      }
      selector {
        kind     = "css"
        value    = "time"
        priority = 1
        then {
          kind  = "attr"
          value = "datetime"
        }
        transform "date" {
          timezone = "+02:00"
        }
      }
    }

    prop "modified" {
      type = "date"
      selector {
        kind     = "attr"
        value    = "meta[property='article:modified_time']@content"
        priority = 2
        transform "date" {
        }
      }
      selector {
        kind     = "jsonld"
        value    = "$..dateModified"
        priority = 1
        transform "date" {
        }
      }
    }
  }

  settings {
    page_limit  = 200
    depth_limit = 2
    delay       = "2s"
    per_host    = 1
  }
}
