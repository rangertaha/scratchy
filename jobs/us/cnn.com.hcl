job "cnn.com" {
  title    = "CNN"
  lang     = "en"
  enabled  = false
  priority = 10
  schedule = "52 3 * * *"
  domains  = ["www.cnn.com"]
  start_urls = [
    "https://www.cnn.com/us",
    "https://www.cnn.com/world",
    "https://www.cnn.com/politics",
    "https://www.cnn.com/business",
    "https://www.cnn.com/profiles/faces-of-cnn",
  ]

  rule {
    id            = "articles"
    allow         = ["^/\\d{4}/\\d{2}/\\d{2}/[a-z-]+/[a-z0-9-]+(/index\\.html)?$"]
    deny          = ["/live-news/", "/video/", "/gallery/", "-vis(/index\\.html)?$"]
    content_types = ["html"]
    extractors    = ["article", "comment"]
  }

  rule {
    id            = "sections"
    allow         = ["^/(us|world|politics|business)$"]
    content_types = ["html"]
  }

  rule {
    id            = "author-index"
    allow         = ["^/profiles/(faces-of-cnn|cnn-leadership)$"]
    content_types = ["html"]
  }

  rule {
    id = "profile"
    allow = [
      "^/(author|authors|people|staff|profile|profiles|journalist|journalists|reporter|reporters|columnist|columnists|team|autor|autora|autores|auteur|auteurs|autore|autori|autoren|yazar|yazarlar|penulis|skribent|forfatter)/[^/?#]+/?$",
    ]
    deny          = ["^/profiles/(faces-of-cnn|cnn-leadership)$"]
    content_types = ["html"]
    follow        = false
    extractor     = "person"
  }

  extractor "article" {
    extends = "article"

    prop "title" {
      selector {
        kind     = "css"
        value    = "h1#maincontent, h1.headline__text"
        priority = 3
      }
      selector {
        kind     = "jsonld"
        value    = "$[?(@.datePublished)].headline"
        priority = 2
      }
      selector {
        kind     = "attr"
        value    = "meta[property='og:title']@content"
        priority = 1
      }
    }

    prop "description" {
      selector {
        kind     = "attr"
        value    = "meta[property='og:description']@content"
        priority = 2
      }
      selector {
        kind     = "attr"
        value    = "meta[name='description']@content"
        priority = 1
      }
    }

    prop "body" {
      type = "list(string)"
      selector {
        kind  = "css"
        value = ".article__content [data-component-name='paragraph']"
        transform "trim" {
        }
      }
    }

    prop "authors" {
      type = "list(string)"
      selector {
        kind     = "jsonld"
        value    = "$[?(@.datePublished)].author[*].name"
        priority = 2
      }
      selector {
        kind     = "css"
        value    = ".byline__name"
        priority = 1
        transform "trim" {
        }
      }
      selector {
        kind  = "css"
        value = ".byline__authors"
        then {
          kind  = "regex"
          value = "(?:By\\s+)?(\\p{Lu}[\\p{L}'’.-]*(?:\\s+\\p{Lu}[\\p{L}'’.-]*)+)"
        }
      }
    }

    prop "published" {
      type = "date"
      selector {
        kind     = "jsonld"
        value    = "$[?(@.datePublished)].datePublished"
        priority = 2
        transform "date" {
        }
      }
      selector {
        kind     = "attr"
        value    = "meta[property='article:published_time']@content"
        priority = 1
        transform "date" {
        }
      }
    }

    prop "modified" {
      type = "date"
      selector {
        kind  = "jsonld"
        value = "$[?(@.dateModified)].dateModified"
        transform "date" {
        }
      }
    }
  }

  extractor "person" {
    extends = "person"

    prop "url" {
      selector {
        kind  = "attr"
        value = "meta[property='og:url']@content"
      }
    }

    prop "name" {
      selector {
        kind  = "css"
        value = "h1.profile__name"
      }
    }

    prop "title" {
      selector {
        kind  = "css"
        value = "h1.profile__name"
      }
    }

    prop "job_title" {
      selector {
        kind  = "css"
        value = ".profile__title"
      }
    }

    prop "description" {
      selector {
        kind  = "css"
        value = ".profile__short-bio-text"
      }
      selector {
        kind  = "attr"
        value = "meta[name='description']@content"
      }
    }

    prop "body" {
      type = "list(string)"
      selector {
        kind  = "css"
        value = ".profile__long-bio .paragraph"
      }
    }

    prop "affiliation" {
      selector {
        kind  = "attr"
        value = "meta[property='og:site_name']@content"
      }
    }

    prop "image" {
      selector {
        kind  = "attr"
        value = "meta[property='og:image']@content"
      }
    }

    prop "same_as" {
      type = "list(string)"
      selector {
        kind  = "attr"
        value = "a.profile__social-link@href"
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
