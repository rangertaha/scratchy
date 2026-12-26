# The extractors every job can name or extend without defining them.

# The chance that a page holds an item, by its address, for pages of which no rule of the job
# says it. The first rule that applies counts. The others have an even chance.

rule {
  id     = "title"
  chance = 0.9
  # Four words or more, as in /news/mayor-opens-new-bridge.html.
  allow = ["(?i)^[^?]*/([^/?_+,-]{2,}[_+,-]+([^/?_+,-][_+,-]+)*){3,}[^/?_+,-]{2,}([_+,-]+[^/?]*)?(/index\\.\\w+|/amp)?/?([?]|$)"]
}

rule {
  id     = "list"
  chance = 0.1
  # Pages that list others or are about the site.
  allow = [
    "(?i)^[^?]*/(about|account|advertise|archive|archives|author|authors|calendar|careers|cart|categories|category|contact|cookies|donate|events|faq|feed|galleries|gallery|help|impressum|imprint|jobs|legal|login|newsletter|newsletters|page|people|podcast|podcasts|privacy|profile|register|rss|search|section|sections|shop|signin|sitemap|staff|store|subscribe|subscription|tag|tags|terms|topic|topics|user|users|video|videos|wp-login)(\\.\\w{1,5})?(/|[?]|$)",
    "^/[?]([^p]|p[^=]|p=[^0-9])",
  ]
}

rule {
  id     = "number"
  chance = 0.9
  # A long number or a date, as in /a/1234567 and /2026/12/bridge.
  allow = ["^[^?]*[0-9]{5}", "^[^?]*/(19|20)[0-9]{2}/[0-9]{1,2}(/|[?]|$)", "^/[?]p=[0-9]"]
}

# A news article or a blog post.
extractor "article" {
  # A front page is no article, though many programs call it one. Some sites mark every
  # page as the front page, but a longer address in og:url or canonical is right then.
  root {
    selector {
      kind  = "xpath"
      value = "/html[//meta[@property='og:url'][string-length(substring-after(substring-after(@content, '//'), '/')) > 12] or //link[@rel='canonical'][string-length(substring-after(substring-after(@href, '//'), '/')) > 12] or (not(body[contains(concat(' ', normalize-space(@class), ' '), ' home ') and (contains(@class, 'wp-') or contains(@class, 'page-id-'))]) and not(//link[@rel='canonical'][@href='/']) and not(//link[@rel='canonical'][string-length(translate(substring-after(@href, '//'), '/', '')) > 0][substring-after(substring-after(@href, '//'), '/') = '']))]"
    }
  }

  prop "url" {
    selector {
      kind     = "attr"
      value    = "link[rel=canonical]@href"
      priority = 4
      transform "absolute_url" {}
    }
    selector {
      kind     = "attr"
      value    = "meta[property='og:url'], meta[name='og:url']@content"
      priority = 3
      transform "absolute_url" {}
    }
    selector {
      kind     = "jsonld"
      value    = "$[?(@['@type']=='Article' || @['@type'][?@=='Article'] || @['@type']=='NewsArticle' || @['@type'][?@=='NewsArticle'] || @['@type']=='BlogPosting' || @['@type'][?@=='BlogPosting'])]"
      priority = 2
      then {
        kind  = "jsonld"
        value = "$[?@ == $.url && match(@, 'https?://.*')]"
      }
    }
    selector {
      kind     = "jsonld"
      value    = "$[?(@['@type']=='Article' || @['@type'][?@=='Article'] || @['@type']=='NewsArticle' || @['@type'][?@=='NewsArticle'] || @['@type']=='BlogPosting' || @['@type'][?@=='BlogPosting'])]"
      priority = 1
      then {
        kind  = "jsonld"
        value = "$[?@ == $.mainEntityOfPage && match(@, 'https?://.*')]"
      }
    }
    selector {
      kind  = "jsonld"
      value = "$[?(@['@type']=='Article' || @['@type'][?@=='Article'] || @['@type']=='NewsArticle' || @['@type'][?@=='NewsArticle'] || @['@type']=='BlogPosting' || @['@type'][?@=='BlogPosting'])].mainEntityOfPage['@id']"
    }
  }

  prop "type" {
    selector {
      kind     = "jsonld"
      value    = "$[?(@['@type']=='Article' || @['@type'][?@=='Article'] || @['@type']=='NewsArticle' || @['@type'][?@=='NewsArticle'] || @['@type']=='BlogPosting' || @['@type'][?@=='BlogPosting'] || @['@type']=='ReportageNewsArticle' || @['@type'][?@=='ReportageNewsArticle'] || @['@type']=='AnalysisNewsArticle' || @['@type'][?@=='AnalysisNewsArticle'] || @['@type']=='OpinionNewsArticle' || @['@type'][?@=='OpinionNewsArticle'] || @['@type']=='BackgroundNewsArticle' || @['@type'][?@=='BackgroundNewsArticle'] || @['@type']=='ReviewNewsArticle' || @['@type'][?@=='ReviewNewsArticle'])]['@type']"
      priority = 2
    }
    selector {
      kind     = "microdata"
      value    = "$[?(@['@type']=='Article' || @['@type'][?@=='Article'] || @['@type']=='NewsArticle' || @['@type'][?@=='NewsArticle'] || @['@type']=='BlogPosting' || @['@type'][?@=='BlogPosting'] || @['@type']=='ReportageNewsArticle' || @['@type'][?@=='ReportageNewsArticle'] || @['@type']=='AnalysisNewsArticle' || @['@type'][?@=='AnalysisNewsArticle'] || @['@type']=='OpinionNewsArticle' || @['@type'][?@=='OpinionNewsArticle'] || @['@type']=='BackgroundNewsArticle' || @['@type'][?@=='BackgroundNewsArticle'] || @['@type']=='ReviewNewsArticle' || @['@type'][?@=='ReviewNewsArticle'])]['@type']"
      priority = 1
    }
    selector {
      kind  = "attr"
      value = "meta[property='og:type'][content='article']@content"
    }
    selector {
      kind  = "attr"
      value = "meta[name='og:type'][content='article' i], meta[property='og:type'][content='article' i]@content"
      transform "replace" {
        pattern = "^.*$"
        with    = "article"
      }
    }
    # What follows are signs of an article on pages that state no type.
    selector {
      kind     = "attr"
      value    = "meta[property='article:published_time'], meta[name='article:published_time']@content"
      priority = -1
      transform "replace" {
        pattern = "(?s)^.*$"
        with    = "Article"
      }
    }
    # WordPress, Blogger and Drupal tell what a page is in the classes of its body.
    selector {
      kind     = "attr"
      value    = "body.single-post, body.item-view, body.node-type-article, body.node-type-story, body.node-type-news, body.node-type-blog, body.page-node-type-article, body.page-node-type-story, body.page-node-type-news, body.page-node-type-blog@class"
      priority = -1
      transform "replace" {
        pattern = "(?s)^.*$"
        with    = "Article"
      }
    }
    selector {
      kind     = "css"
      value    = "[itemprop='articleBody']"
      priority = -1
      transform "replace" {
        pattern = "(?s)^.*$"
        with    = "Article"
      }
    }
    # The only article on the page, with a title and a date.
    selector {
      kind     = "xpath"
      value    = "//article[count(//article) = 1][.//h1][.//time]"
      priority = -1
      transform "replace" {
        pattern = "(?s)^.*$"
        with    = "Article"
      }
    }
  }

  prop "title" {
    selector {
      kind     = "jsonld"
      value    = "$[?(@['@type']=='Article' || @['@type'][?@=='Article'] || @['@type']=='NewsArticle' || @['@type'][?@=='NewsArticle'] || @['@type']=='BlogPosting' || @['@type'][?@=='BlogPosting'])].headline"
      priority = 4
    }
    selector {
      kind     = "microdata"
      value    = "$[?(@['@type']=='Article' || @['@type'][?@=='Article'] || @['@type']=='NewsArticle' || @['@type'][?@=='NewsArticle'] || @['@type']=='BlogPosting' || @['@type'][?@=='BlogPosting'])].headline"
      priority = 3
    }
    selector {
      kind     = "attr"
      value    = "meta[property='og:title'], meta[name='og:title']@content"
      priority = 2
    }
    selector {
      kind     = "attr"
      value    = "meta[property='twitter:title'], meta[name='twitter:title']@content"
      priority = 1
    }
    selector {
      kind  = "css"
      value = "h1.entry-title, h1.post-title, h1[itemprop='headline'], article h1"
      transform "trim" {}
    }
    selector {
      kind  = "css"
      value = "h1"
    }
    selector {
      kind     = "css"
      value    = "head title"
      priority = -9
      transform "trim" {}
    }
  }

  prop "description" {
    selector {
      kind     = "attr"
      value    = "meta[property='og:description'], meta[name='og:description']@content"
      priority = 3
    }
    selector {
      kind     = "jsonld"
      value    = "$[?(@['@type']=='Article' || @['@type'][?@=='Article'] || @['@type']=='NewsArticle' || @['@type'][?@=='NewsArticle'] || @['@type']=='BlogPosting' || @['@type'][?@=='BlogPosting'])].description"
      priority = 2
    }
    selector {
      kind     = "attr"
      value    = "meta[name='description']@content"
      priority = 1
    }
    selector {
      kind  = "attr"
      value = "meta[property='twitter:description'], meta[name='twitter:description']@content"
    }
  }

  prop "body" {
    type = "list(string)"
    selector {
      kind     = "jsonld"
      value    = "$[?(@['@type']=='Article' || @['@type'][?@=='Article'] || @['@type']=='NewsArticle' || @['@type'][?@=='NewsArticle'] || @['@type']=='BlogPosting' || @['@type'][?@=='BlogPosting'])].articleBody"
      priority = 1
    }
    selector {
      kind  = "css"
      value = "article p"
    }
    selector {
      kind     = "css"
      value    = "[itemprop='articleBody'] p, .entry-content p, .article-body p, .article__body p, .article-content p, .post-content p, .story-body p"
      priority = -1
    }
    # Paragraphs with a sentence in them or next to them, wherever they are.
    selector {
      kind     = "xpath"
      value    = "//p[../p[string-length(normalize-space(.)) >= 60]][not(ancestor::*[self::nav or self::footer or self::aside or self::form or self::figure or (not(self::html or self::body or self::main or self::article) and not(.//h1) and (contains(@class, 'comment') or contains(@class, 'footer') or contains(@class, 'cookie') or contains(@class, 'consent') or contains(@class, 'newsletter') or contains(@class, 'related') or contains(@class, 'sidebar') or contains(@class, 'modal') or @role='dialog'))])]"
      priority = -2
    }
    # Text that is parted by line breaks.
    selector {
      kind     = "xpath"
      value    = "//*[self::div or self::td or self::section or self::article][count(br) >= 2][string-length(normalize-space(.)) >= 200][not(.//div or .//table or .//p)][not(ancestor-or-self::*[self::nav or self::footer or self::aside or self::form or self::figure or (not(self::html or self::body or self::main or self::article) and not(.//h1) and (contains(@class, 'comment') or contains(@class, 'footer') or contains(@class, 'cookie') or contains(@class, 'consent') or contains(@class, 'newsletter') or contains(@class, 'related') or contains(@class, 'sidebar') or contains(@class, 'modal') or @role='dialog'))])]"
      priority = -3
    }
  }

  prop "published" {
    type = "date"
    selector {
      kind     = "jsonld"
      value    = "$[?(@['@type']=='Article' || @['@type'][?@=='Article'] || @['@type']=='NewsArticle' || @['@type'][?@=='NewsArticle'] || @['@type']=='BlogPosting' || @['@type'][?@=='BlogPosting'])].datePublished"
      priority = 4
    }
    selector {
      kind     = "microdata"
      value    = "$[?(@['@type']=='Article' || @['@type'][?@=='Article'] || @['@type']=='NewsArticle' || @['@type'][?@=='NewsArticle'] || @['@type']=='BlogPosting' || @['@type'][?@=='BlogPosting'])].datePublished"
      priority = 3
    }
    selector {
      kind     = "attr"
      value    = "meta[property='article:published_time'], meta[name='article:published_time']@content"
      priority = 2
    }
    selector {
      kind     = "attr"
      value    = "meta[itemprop='datePublished']@content"
      priority = 1
    }
    selector {
      kind  = "attr"
      value = "meta[property='parsely-pub-date'], meta[name='parsely-pub-date']@content"
    }
    selector {
      kind  = "attr"
      value = "time[datetime]@datetime"
    }
    # A date just below the title.
    selector {
      kind     = "xpath"
      value    = "(//h1)[1]/following::*[position() <= 25][self::time or contains(translate(@class, 'DATEPUBLISHOMSRN', 'datepublishomsrn'), 'date') or contains(translate(@class, 'DATEPUBLISHOMSRN', 'datepublishomsrn'), 'publish') or contains(translate(@class, 'DATEPUBLISHOMSRN', 'datepublishomsrn'), 'posted') or contains(translate(@class, 'DATEPUBLISHOMSRN', 'datepublishomsrn'), 'timestamp')][not(self::script or self::style or self::meta) and string-length(normalize-space(.)) < 60 and not(contains(translate(@class, 'DATEPUBLISHOMSRN', 'datepublishomsrn'), 'update') or contains(translate(@class, 'DATEPUBLISHOMSRN', 'datepublishomsrn'), 'modif')) and not(ancestor-or-self::*[self::nav or self::footer or self::aside or contains(@class, 'comment') or contains(@class, 'related') or contains(@class, 'sidebar') or contains(@class, 'recent')])][position() <= 2]"
      priority = -1
    }
  }

  prop "modified" {
    type = "date"
    selector {
      kind     = "jsonld"
      value    = "$[?(@['@type']=='Article' || @['@type'][?@=='Article'] || @['@type']=='NewsArticle' || @['@type'][?@=='NewsArticle'] || @['@type']=='BlogPosting' || @['@type'][?@=='BlogPosting'])].dateModified"
      priority = 4
    }
    selector {
      kind     = "microdata"
      value    = "$[?(@['@type']=='Article' || @['@type'][?@=='Article'] || @['@type']=='NewsArticle' || @['@type'][?@=='NewsArticle'] || @['@type']=='BlogPosting' || @['@type'][?@=='BlogPosting'])].dateModified"
      priority = 3
    }
    selector {
      kind     = "attr"
      value    = "meta[property='article:modified_time'], meta[name='article:modified_time']@content"
      priority = 2
    }
    selector {
      kind     = "attr"
      value    = "meta[property='og:updated_time'], meta[name='og:updated_time']@content"
      priority = 1
    }
    selector {
      kind  = "attr"
      value = "meta[itemprop='dateModified']@content"
    }
  }

  prop "authors" {
    type = "list(string)"
    selector {
      kind     = "jsonld"
      value    = "$[?(@['@type']=='Article' || @['@type'][?@=='Article'] || @['@type']=='NewsArticle' || @['@type'][?@=='NewsArticle'] || @['@type']=='BlogPosting' || @['@type'][?@=='BlogPosting'])]"
      priority = 5
      then {
        kind  = "jsonld"
        value = "$[?@ == $.author && search(@, '.')]"
      }
    }
    selector {
      kind     = "jsonld"
      value    = "$[?(@['@type']=='Article' || @['@type'][?@=='Article'] || @['@type']=='NewsArticle' || @['@type'][?@=='NewsArticle'] || @['@type']=='BlogPosting' || @['@type'][?@=='BlogPosting'])].author.name"
      priority = 4
    }
    selector {
      kind     = "jsonld"
      value    = "$[?(@['@type']=='Article' || @['@type'][?@=='Article'] || @['@type']=='NewsArticle' || @['@type'][?@=='NewsArticle'] || @['@type']=='BlogPosting' || @['@type'][?@=='BlogPosting'])].author[*].name"
      priority = 3
    }
    selector {
      kind     = "attr"
      value    = "meta[name='author']@content"
      priority = 2
    }
    selector {
      kind     = "attr"
      value    = "meta[property='article:author'], meta[name='article:author']@content"
      priority = 1
    }
    selector {
      kind  = "jsonld"
      value = "$[?(@['@type']=='Person' || @['@type'][?@=='Person'])].name"
    }
    selector {
      kind     = "attr"
      value    = "meta[property='parsely-author'], meta[name='parsely-author']@content"
      priority = -1
    }
    selector {
      kind     = "css"
      value    = "a[rel=author]"
      priority = -2
      transform "trim" {}
    }
    transform "replace" {
      pattern = "^https?://.*"
      with    = ""
    }
    transform "replace" {
      pattern = "^(?i:written by|by):? +(\\p{Lu})"
      with    = "$1"
    }
    transform "replace" {
      pattern = "^(.*\\pL.*?)[ ,(<]+[^ ]+@[^ ]+$"
      with    = "$1"
    }
  }

  prop "image" {
    selector {
      kind     = "attr"
      value    = "meta[property='og:image'], meta[name='og:image']@content"
      priority = 5
      transform "absolute_url" {}
    }
    selector {
      kind     = "attr"
      value    = "meta[property='twitter:image'], meta[name='twitter:image']@content"
      priority = 4
      transform "absolute_url" {}
    }
    selector {
      kind     = "jsonld"
      value    = "$[?(@['@type']=='Article' || @['@type'][?@=='Article'] || @['@type']=='NewsArticle' || @['@type'][?@=='NewsArticle'] || @['@type']=='BlogPosting' || @['@type'][?@=='BlogPosting'])].image.url"
      priority = 3
      transform "absolute_url" {}
    }
    selector {
      kind     = "jsonld"
      value    = "$[?(@['@type']=='Article' || @['@type'][?@=='Article'] || @['@type']=='NewsArticle' || @['@type'][?@=='NewsArticle'] || @['@type']=='BlogPosting' || @['@type'][?@=='BlogPosting'])].image[0].url"
      priority = 2
      transform "absolute_url" {}
    }
    selector {
      kind     = "jsonld"
      value    = "$[?(@['@type']=='Article' || @['@type'][?@=='Article'] || @['@type']=='NewsArticle' || @['@type'][?@=='NewsArticle'] || @['@type']=='BlogPosting' || @['@type'][?@=='BlogPosting'])]"
      priority = 1
      then {
        kind  = "jsonld"
        value = "$[?@ == $.image && search(@, '.')]"
      }
      transform "absolute_url" {}
    }
    selector {
      kind  = "jsonld"
      value = "$[?(@['@type']=='Article' || @['@type'][?@=='Article'] || @['@type']=='NewsArticle' || @['@type'][?@=='NewsArticle'] || @['@type']=='BlogPosting' || @['@type'][?@=='BlogPosting'])]"
      then {
        kind  = "jsonld"
        value = "$.image[?match(@, 'https?://.*')]"
      }
      transform "absolute_url" {}
    }
  }

  prop "language" {
    selector {
      kind     = "attr"
      value    = "html[lang]@lang"
      priority = 2
    }
    selector {
      kind     = "attr"
      value    = "meta[property='og:locale'], meta[name='og:locale']@content"
      priority = 1
    }
    selector {
      kind  = "attr"
      value = "meta[http-equiv='content-language']@content"
    }
  }

  prop "section" {
    selector {
      kind     = "attr"
      value    = "meta[property='article:section'], meta[name='article:section']@content"
      priority = 1
      transform "unescape" {}
    }
    selector {
      kind  = "attr"
      value = "meta[property='parsely-section'], meta[name='parsely-section']@content"
      transform "unescape" {}
    }
  }

  prop "topics" {
    type = "list(string)"
    selector {
      kind     = "attr"
      value    = "meta[property='article:tag'], meta[name='article:tag']@content"
      priority = 3
      transform "unescape" {}
    }
    selector {
      kind     = "attr"
      value    = "meta[property='news_keywords'], meta[name='news_keywords']@content"
      priority = 2
      transform "split" {
        on = ","
      }
      transform "unescape" {}
    }
    selector {
      kind     = "attr"
      value    = "meta[property='keywords'], meta[name='keywords']@content"
      priority = 1
      transform "split" {
        on = ","
      }
      transform "unescape" {}
    }
    selector {
      kind  = "attr"
      value = "meta[property='parsely-tags'], meta[name='parsely-tags']@content"
      transform "split" {
        on = ","
      }
      transform "unescape" {}
    }
  }
}

# An author's or staff member's profile, from what the page states of a Person.
extractor "person" {
  prop "url" {
    selector {
      kind  = "jsonld"
      value = "$[?(@['@type']=='Person' || @['@type'][?@=='Person'])].url"
    }
    selector {
      kind     = "attr"
      value    = "link[rel=canonical]@href"
      priority = -1
      transform "clean_url" {}
    }
    selector {
      kind     = "attr"
      value    = "meta[property='og:url']@content"
      priority = -2
      transform "clean_url" {}
    }
  }

  prop "name" {
    required = true
    selector {
      kind  = "jsonld"
      value = "$[?(@['@type']=='Person' || @['@type'][?@=='Person'])].name"
    }
    # Many pages about an author say so only in their address or og:type.
    selector {
      kind     = "css"
      value    = "html:has(meta[property='og:type'][content='profile'], link[rel=canonical][href*='/author/'], meta[property='og:url'][content*='/author/'], link[rel=canonical][href*='/authors/'], meta[property='og:url'][content*='/authors/'], link[rel=canonical][href*='/autor/'], meta[property='og:url'][content*='/autor/'], link[rel=canonical][href*='/autores/'], meta[property='og:url'][content*='/autores/'], link[rel=canonical][href*='/auteur/'], meta[property='og:url'][content*='/auteur/'], link[rel=canonical][href*='/auteurs/'], meta[property='og:url'][content*='/auteurs/'], link[rel=canonical][href*='/staff/'], meta[property='og:url'][content*='/staff/'], link[rel=canonical][href*='/profile/'], meta[property='og:url'][content*='/profile/'], link[rel=canonical][href*='/profiles/'], meta[property='og:url'][content*='/profiles/'], link[rel=canonical][href*='/journalist/'], meta[property='og:url'][content*='/journalist/'], link[rel=canonical][href*='/journalists/'], meta[property='og:url'][content*='/journalists/'], link[rel=canonical][href*='/reporter/'], meta[property='og:url'][content*='/reporter/'], link[rel=canonical][href*='/reporters/'], meta[property='og:url'][content*='/reporters/'], link[rel=canonical][href*='/columnist/'], meta[property='og:url'][content*='/columnist/'], link[rel=canonical][href*='/columnists/'], meta[property='og:url'][content*='/columnists/'], link[rel=canonical][href*='/autore/'], meta[property='og:url'][content*='/autore/'], link[rel=canonical][href*='/yazar/'], meta[property='og:url'][content*='/yazar/'], link[rel=canonical][href*='/yazarlar/'], meta[property='og:url'][content*='/yazarlar/'], link[rel=canonical][href*='/penulis/'], meta[property='og:url'][content*='/penulis/']) h1, body.archive.author h1"
      priority = -1
      transform "trim" {}
      transform "replace" {
        pattern = "(?i)^((all )?(articles|stories|posts|news) (written )?(by|from)|author|autore?|auteur)\\s*:?\\s+"
        with    = ""
      }
    }
    selector {
      kind     = "attr"
      value    = "html:has(meta[property='og:type'][content='profile']) meta[property='og:title']@content"
      priority = -2
      transform "replace" {
        pattern = "(?i)^((all )?(articles|stories|posts|news) (written )?(by|from)|author|autore?|auteur)\\s*:?\\s+"
        with    = ""
      }
      transform "replace" {
        pattern = "(?i)(, author at | [|–—-] ).*$"
        with    = ""
      }
    }
  }

  prop "description" {
    selector {
      kind  = "jsonld"
      value = "$[?(@['@type']=='Person' || @['@type'][?@=='Person'])].description"
    }
    selector {
      kind     = "attr"
      value    = "html:has(meta[property='og:type'][content='profile']) meta[property='og:description']@content"
      priority = -1
    }
  }

  prop "job_title" {
    selector {
      kind  = "jsonld"
      value = "$[?(@['@type']=='Person' || @['@type'][?@=='Person'])].jobTitle"
    }
  }

  prop "affiliation" {
    selector {
      kind     = "jsonld"
      value    = "$[?(@['@type']=='Person' || @['@type'][?@=='Person'])].worksFor.name"
      priority = 2
    }
    selector {
      kind     = "jsonld"
      value    = "$[?(@['@type']=='Person' || @['@type'][?@=='Person'])].affiliation.name"
      priority = 1
    }
    selector {
      kind  = "jsonld"
      value = "$[?(@['@type']=='Person' || @['@type'][?@=='Person'])]"
      then {
        kind  = "jsonld"
        value = "$[?@ == $.affiliation && search(@, '.')]"
      }
    }
  }

  prop "image" {
    selector {
      kind     = "jsonld"
      value    = "$[?(@['@type']=='Person' || @['@type'][?@=='Person'])].image.url"
      priority = 3
      transform "absolute_url" {}
    }
    selector {
      kind     = "jsonld"
      value    = "$[?(@['@type']=='Person' || @['@type'][?@=='Person'])].image[0].url"
      priority = 2
      transform "absolute_url" {}
    }
    selector {
      kind     = "jsonld"
      value    = "$[?(@['@type']=='Person' || @['@type'][?@=='Person'])]"
      priority = 1
      then {
        kind  = "jsonld"
        value = "$[?@ == $.image && match(@, 'https?://.*')]"
      }
    }
    selector {
      kind  = "jsonld"
      value = "$[?(@['@type']=='Person' || @['@type'][?@=='Person'])]"
      then {
        kind  = "jsonld"
        value = "$.image[?match(@, 'https?://.*')]"
      }
    }
  }

  prop "same_as" {
    type = "list(string)"
    selector {
      kind     = "jsonld"
      value    = "$[?(@['@type']=='Person' || @['@type'][?@=='Person'])].sameAs"
      priority = 1
    }
    selector {
      kind  = "attr"
      value = "a[rel=me]@href"
    }
  }

  prop "published" {
    type = "date"
    selector {
      kind  = "jsonld"
      value = "$[?(@['@type']=='ProfilePage' || @['@type'][?@=='ProfilePage'])].dateCreated"
    }
  }

  prop "modified" {
    type = "date"
    selector {
      kind  = "jsonld"
      value = "$[?(@['@type']=='ProfilePage' || @['@type'][?@=='ProfilePage'])].dateModified"
    }
  }
}

# What readers wrote under a page, an item for each. It knows WordPress and wpDiscuz, SPIP,
# themes that only number their comments, microdata, JSON-LD and the feeds of comments.
extractor "comment" {
  root {
    many = true
    selector {
      kind     = "css"
      value    = ".comment-content:has(.comment-author-name)"
      priority = 8
    }
    selector {
      kind     = "css"
      value    = ".wpd-comment-right"
      priority = 7
    }
    selector {
      kind     = "css"
      value    = ".comment-body"
      priority = 6
    }
    selector {
      kind     = "css"
      value    = ".comment-item > .comment"
      priority = 5
    }
    selector {
      kind     = "css"
      value    = "[itemprop='comment']"
      priority = 4
    }
    selector {
      kind     = "css"
      value    = "li[id^='comment-'] > :first-child, div[id^='comment-']:has(.comment-content, .comment-text)"
      priority = 3
    }
    selector {
      kind     = "jsonld"
      value    = "$..[?(@['@type']=='Comment' || @['@type'][?@=='Comment'])]"
      priority = 2
    }
    selector {
      kind     = "xpath"
      value    = "//item[contains(link, '#comment') or contains(guid, '#comment')]"
      priority = 1
    }
  }

  prop "body" {
    required = true
    selector {
      kind     = "css"
      value    = ".comment-content:has(.comment-author-name) .comment-body"
      priority = 6
      transform "sanitize" {}
    }
    selector {
      kind     = "css"
      value    = ".wpd-comment-text, .comment-content, .comment-texte, .comment-text, .comment_content, [itemprop='text']"
      priority = 5
      transform "sanitize" {}
    }
    selector {
      kind     = "xpath"
      value    = "./p"
      priority = 4
      transform "join" {
        with    = " "
      }
      transform "sanitize" {}
    }
    selector {
      kind     = "xpath"
      value    = ".//p"
      priority = 3
      transform "join" {
        with    = " "
      }
      transform "sanitize" {}
    }
    selector {
      kind     = "jsonld"
      value    = "$.text"
      priority = 2
      transform "sanitize" {}
    }
    selector {
      kind     = "xpath"
      value    = "./*[name()='content:encoded']"
      priority = 1
      transform "sanitize" {}
    }
    selector {
      kind     = "xpath"
      value    = "./description"
      priority = 0
      transform "sanitize" {}
    }
  }

  prop "author" {
    selector {
      kind     = "css"
      value    = ".wpd-comment-author, .comment-author .fn, .comment-author-name, [itemprop='author'] [itemprop='name']"
      priority = 5
      transform "trim" {}
    }
    selector {
      kind     = "css"
      value    = ".fn, .comment-meta > strong, .comment-author, .comment_author, [itemprop='author']"
      priority = 4
      transform "trim" {}
    }
    selector {
      kind     = "css"
      value    = ".comment-author-link, footer cite"
      priority = 3
      transform "trim" {}
    }
    selector {
      kind     = "jsonld"
      value    = "$.author.name"
      priority = 3
    }
    selector {
      kind     = "jsonld"
      value    = "$.author[0].name"
      priority = 2
    }
    selector {
      kind     = "xpath"
      value    = "./*[name()='dc:creator']"
      priority = 1
      transform "trim" {}
    }
  }

  prop "published" {
    type = "date"
    selector {
      kind     = "attr"
      value    = "time@datetime"
      priority = 6
    }
    selector {
      kind     = "attr"
      value    = "[itemprop='dateCreated'], [itemprop='datePublished']@content"
      priority = 5
    }
    selector {
      kind     = "attr"
      value    = ".wpd-comment-date@title"
      priority = 4
    }
    selector {
      kind     = "css"
      value    = ".comment-metadata a, .comment-meta a, .comment-date, .comment-time"
      priority = 3
    }
    selector {
      kind     = "attr"
      value    = "a[href*='/comment/'][title]@title"
      priority = 3
    }
    selector {
      kind     = "css"
      value    = "footer time"
      priority = 3
    }
    selector {
      kind     = "jsonld"
      value    = "$.dateCreated"
      priority = 2
    }
    selector {
      kind     = "jsonld"
      value    = "$.datePublished"
      priority = 1
    }
    selector {
      kind     = "xpath"
      value    = "./pubDate"
      priority = 0
    }
  }

  prop "votes" {
    type = "number"
    selector {
      kind     = "xpath"
      value    = ".//*[contains(@class, 'wpd-vote-result')]"
      priority = 2
    }
    selector {
      kind     = "jsonld"
      value    = "$.upvoteCount"
      priority = 1
    }
  }

  prop "parent" {
    selector {
      kind     = "xpath"
      value    = "ancestor::li[starts-with(@id, 'comment-')][2]/@id"
      priority = 2
      transform "replace" {
        pattern = "^div-"
        with    = ""
      }
      transform "anchor" {}
    }
    selector {
      kind     = "jsonld"
      value    = "$.parentItem.url"
      priority = 1
    }
  }

  prop "url" {
    selector {
      kind     = "attr"
      value    = ".comment-metadata a[href*='/'][href*='#comment'], .comment-meta a[href*='/'][href*='#comment']@href"
      priority = 6
      transform "absolute_url" {}
    }
    selector {
      kind     = "attr"
      value    = ".comment-meta a[rel~='bookmark'][href^='#']@href"
      priority = 5
      transform "anchor" {}
    }
    selector {
      kind     = "xpath"
      value    = "./@id[contains(., 'comment-')]"
      priority = 5
      transform "replace" {
        pattern = "^div-"
        with    = ""
      }
      transform "anchor" {}
    }
    selector {
      kind     = "xpath"
      value    = "ancestor::li[starts-with(@id, 'comment-')][1]/@id"
      priority = 4
      transform "replace" {
        pattern = "^div-"
        with    = ""
      }
      transform "anchor" {}
    }
    selector {
      kind     = "attr"
      value    = "a[href*='/comment/'][title]@href"
      priority = 3
      transform "absolute_url" {}
    }
    selector {
      kind     = "jsonld"
      value    = "$.url"
      priority = 3
    }
    selector {
      kind     = "xpath"
      value    = "./link"
      priority = 2
    }
  }
}

# What a page of any kind says about itself, whichever tags it uses for it.
extractor "metadata" {
  prop "url" {
    selector {
      kind     = "attr"
      value    = "link[rel=canonical]@href"
      priority = 2
      transform "clean_url" {}
    }
    selector {
      kind     = "attr"
      value    = "meta[property='og:url'], meta[name='og:url']@content"
      priority = 1
      transform "clean_url" {}
    }
    selector {
      kind  = "attr"
      value = "meta[property='twitter:url'], meta[name='twitter:url']@content"
      transform "clean_url" {}
    }
  }

  prop "type" {
    selector {
      kind  = "attr"
      value = "meta[property='og:type'], meta[name='og:type']@content"
    }
  }

  prop "title" {
    selector {
      kind     = "attr"
      value    = "meta[property='og:title'], meta[name='og:title']@content"
      priority = 6
      transform "unescape" {}
    }
    selector {
      kind     = "attr"
      value    = "meta[property='twitter:title'], meta[name='twitter:title']@content"
      priority = 5
      transform "unescape" {}
    }
    selector {
      kind     = "attr"
      value    = "meta[itemprop='name']@content"
      priority = 4
      transform "unescape" {}
    }
    selector {
      kind     = "attr"
      value    = "meta[itemprop='headline']@content"
      priority = 3
      transform "unescape" {}
    }
    selector {
      kind     = "attr"
      value    = "meta[property='parsely-title'], meta[name='parsely-title']@content"
      priority = 2
      transform "unescape" {}
    }
    selector {
      kind     = "attr"
      value    = "meta[property='title'], meta[name='title']@content"
      priority = 1
      transform "unescape" {}
    }
    selector {
      kind  = "css"
      value = "head title"
      transform "unescape" {}
    }
  }

  prop "description" {
    selector {
      kind     = "attr"
      value    = "meta[property='og:description'], meta[name='og:description']@content"
      priority = 3
      transform "unescape" {}
    }
    selector {
      kind     = "attr"
      value    = "meta[property='description'], meta[name='description']@content"
      priority = 2
      transform "unescape" {}
    }
    selector {
      kind     = "attr"
      value    = "meta[property='twitter:description'], meta[name='twitter:description']@content"
      priority = 1
      transform "unescape" {}
    }
    selector {
      kind  = "attr"
      value = "meta[itemprop='description']@content"
      transform "unescape" {}
    }
  }

  prop "image" {
    selector {
      kind     = "attr"
      value    = "meta[property='og:image:secure_url'], meta[name='og:image:secure_url']@content"
      priority = 5
      transform "absolute_url" {}
    }
    selector {
      kind     = "attr"
      value    = "meta[property='og:image'], meta[name='og:image']@content"
      priority = 4
      transform "absolute_url" {}
    }
    selector {
      kind     = "attr"
      value    = "meta[property='twitter:image'], meta[name='twitter:image']@content"
      priority = 3
      transform "absolute_url" {}
    }
    selector {
      kind     = "attr"
      value    = "meta[property='twitter:image:src'], meta[name='twitter:image:src']@content"
      priority = 2
      transform "absolute_url" {}
    }
    selector {
      kind     = "attr"
      value    = "meta[itemprop='image']@content"
      priority = 1
      transform "absolute_url" {}
    }
    selector {
      kind  = "attr"
      value = "link[rel=image_src]@href"
      transform "absolute_url" {}
    }
  }

  prop "site_name" {
    selector {
      kind     = "attr"
      value    = "meta[property='og:site_name'], meta[name='og:site_name']@content"
      priority = 2
      transform "unescape" {}
    }
    selector {
      kind     = "attr"
      value    = "meta[property='application-name'], meta[name='application-name']@content"
      priority = 1
      transform "unescape" {}
    }
    selector {
      kind  = "attr"
      value = "meta[property='apple-mobile-web-app-title'], meta[name='apple-mobile-web-app-title']@content"
      transform "unescape" {}
    }
  }

  prop "language" {
    selector {
      kind     = "attr"
      value    = "html[lang]@lang"
      priority = 2
    }
    selector {
      kind     = "attr"
      value    = "meta[property='og:locale'], meta[name='og:locale']@content"
      priority = 1
    }
    selector {
      kind  = "attr"
      value = "meta[http-equiv='content-language']@content"
    }
  }

  prop "authors" {
    type = "list(string)"
    selector {
      kind     = "attr"
      value    = "meta[property='author'], meta[name='author']@content"
      priority = 4
      transform "unescape" {}
    }
    selector {
      kind     = "attr"
      value    = "meta[property='article:author'], meta[name='article:author']@content"
      priority = 3
      transform "unescape" {}
    }
    selector {
      kind     = "attr"
      value    = "meta[property='parsely-author'], meta[name='parsely-author']@content"
      priority = 2
      transform "unescape" {}
    }
    selector {
      kind     = "attr"
      value    = "meta[property='dc.creator'], meta[name='dc.creator']@content"
      priority = 1
      transform "unescape" {}
    }
    selector {
      kind  = "attr"
      value = "meta[property='twitter:creator'], meta[name='twitter:creator']@content"
      transform "unescape" {}
    }
  }

  prop "published" {
    type = "date"
    selector {
      kind     = "attr"
      value    = "meta[property='article:published_time'], meta[name='article:published_time']@content"
      priority = 9
    }
    selector {
      kind     = "attr"
      value    = "meta[property='og:article:published_time'], meta[name='og:article:published_time']@content"
      priority = 8
    }
    selector {
      kind     = "attr"
      value    = "meta[itemprop='datePublished']@content"
      priority = 7
    }
    selector {
      kind     = "attr"
      value    = "meta[property='parsely-pub-date'], meta[name='parsely-pub-date']@content"
      priority = 6
    }
    selector {
      kind     = "attr"
      value    = "meta[property='pubdate'], meta[name='pubdate']@content"
      priority = 5
    }
    selector {
      kind     = "attr"
      value    = "meta[property='publishdate'], meta[name='publishdate']@content"
      priority = 4
    }
    selector {
      kind     = "attr"
      value    = "meta[property='publish-date'], meta[name='publish-date']@content"
      priority = 3
    }
    selector {
      kind     = "attr"
      value    = "meta[property='dc.date.issued'], meta[name='dc.date.issued']@content"
      priority = 2
    }
    selector {
      kind     = "attr"
      value    = "meta[property='date'], meta[name='date']@content"
      priority = 1
    }
    selector {
      kind  = "jsonld"
      value = "$[*].datePublished"
    }
  }

  prop "modified" {
    type = "date"
    selector {
      kind     = "attr"
      value    = "meta[property='article:modified_time'], meta[name='article:modified_time']@content"
      priority = 5
    }
    selector {
      kind     = "attr"
      value    = "meta[property='og:article:modified_time'], meta[name='og:article:modified_time']@content"
      priority = 4
    }
    selector {
      kind     = "attr"
      value    = "meta[property='og:updated_time'], meta[name='og:updated_time']@content"
      priority = 3
    }
    selector {
      kind     = "attr"
      value    = "meta[itemprop='dateModified']@content"
      priority = 2
    }
    selector {
      kind     = "attr"
      value    = "meta[property='last-modified'], meta[name='last-modified']@content"
      priority = 1
    }
    selector {
      kind  = "jsonld"
      value = "$[*].dateModified"
    }
  }

  prop "section" {
    selector {
      kind     = "attr"
      value    = "meta[property='article:section'], meta[name='article:section']@content"
      priority = 1
      transform "unescape" {}
    }
    selector {
      kind  = "attr"
      value = "meta[property='parsely-section'], meta[name='parsely-section']@content"
      transform "unescape" {}
    }
  }

  prop "tags" {
    type = "list(string)"
    selector {
      kind     = "attr"
      value    = "meta[property='article:tag'], meta[name='article:tag']@content"
      priority = 3
      transform "unescape" {}
    }
    selector {
      kind     = "attr"
      value    = "meta[property='news_keywords'], meta[name='news_keywords']@content"
      priority = 2
      transform "split" {
        on = ","
      }
      transform "unescape" {}
    }
    selector {
      kind     = "attr"
      value    = "meta[property='keywords'], meta[name='keywords']@content"
      priority = 1
      transform "split" {
        on = ","
      }
      transform "unescape" {}
    }
    selector {
      kind  = "attr"
      value = "meta[property='parsely-tags'], meta[name='parsely-tags']@content"
      transform "split" {
        on = ","
      }
      transform "unescape" {}
    }
  }
}

# The Open Graph tags, and those for articles and products.
extractor "opengraph" {
  prop "url" {
    selector {
      kind  = "attr"
      value = "meta[property='og:url'], meta[name='og:url']@content"
      transform "clean_url" {}
    }
  }

  prop "type" {
    selector {
      kind  = "attr"
      value = "meta[property='og:type'], meta[name='og:type']@content"
    }
  }

  prop "title" {
    selector {
      kind  = "attr"
      value = "meta[property='og:title'], meta[name='og:title']@content"
      transform "unescape" {}
    }
  }

  prop "description" {
    selector {
      kind  = "attr"
      value = "meta[property='og:description'], meta[name='og:description']@content"
      transform "unescape" {}
    }
  }

  prop "site_name" {
    selector {
      kind  = "attr"
      value = "meta[property='og:site_name'], meta[name='og:site_name']@content"
      transform "unescape" {}
    }
  }

  prop "locale" {
    selector {
      kind  = "attr"
      value = "meta[property='og:locale'], meta[name='og:locale']@content"
    }
  }

  prop "images" {
    type = "list(string)"
    selector {
      kind     = "attr"
      value    = "meta[property='og:image'], meta[name='og:image']@content"
      priority = 2
      transform "absolute_url" {}
    }
    selector {
      kind     = "attr"
      value    = "meta[property='og:image:url'], meta[name='og:image:url']@content"
      priority = 1
      transform "absolute_url" {}
    }
    selector {
      kind  = "attr"
      value = "meta[property='og:image:secure_url'], meta[name='og:image:secure_url']@content"
      transform "absolute_url" {}
    }
  }

  prop "image_alt" {
    selector {
      kind  = "attr"
      value = "meta[property='og:image:alt'], meta[name='og:image:alt']@content"
      transform "unescape" {}
    }
  }

  prop "video" {
    selector {
      kind     = "attr"
      value    = "meta[property='og:video:secure_url'], meta[name='og:video:secure_url']@content"
      priority = 2
      transform "absolute_url" {}
    }
    selector {
      kind     = "attr"
      value    = "meta[property='og:video:url'], meta[name='og:video:url']@content"
      priority = 1
      transform "absolute_url" {}
    }
    selector {
      kind  = "attr"
      value = "meta[property='og:video'], meta[name='og:video']@content"
      transform "absolute_url" {}
    }
  }

  prop "audio" {
    selector {
      kind     = "attr"
      value    = "meta[property='og:audio:secure_url'], meta[name='og:audio:secure_url']@content"
      priority = 2
      transform "absolute_url" {}
    }
    selector {
      kind     = "attr"
      value    = "meta[property='og:audio:url'], meta[name='og:audio:url']@content"
      priority = 1
      transform "absolute_url" {}
    }
    selector {
      kind  = "attr"
      value = "meta[property='og:audio'], meta[name='og:audio']@content"
      transform "absolute_url" {}
    }
  }

  prop "published" {
    type = "date"
    selector {
      kind     = "attr"
      value    = "meta[property='article:published_time'], meta[name='article:published_time']@content"
      priority = 1
    }
    selector {
      kind  = "attr"
      value = "meta[property='og:article:published_time'], meta[name='og:article:published_time']@content"
    }
  }

  prop "modified" {
    type = "date"
    selector {
      kind     = "attr"
      value    = "meta[property='article:modified_time'], meta[name='article:modified_time']@content"
      priority = 2
    }
    selector {
      kind     = "attr"
      value    = "meta[property='og:article:modified_time'], meta[name='og:article:modified_time']@content"
      priority = 1
    }
    selector {
      kind  = "attr"
      value = "meta[property='og:updated_time'], meta[name='og:updated_time']@content"
    }
  }

  prop "authors" {
    type = "list(string)"
    selector {
      kind     = "attr"
      value    = "meta[property='article:author'], meta[name='article:author']@content"
      priority = 1
      transform "unescape" {}
    }
    selector {
      kind  = "attr"
      value = "meta[property='og:article:author'], meta[name='og:article:author']@content"
      transform "unescape" {}
    }
  }

  prop "section" {
    selector {
      kind     = "attr"
      value    = "meta[property='article:section'], meta[name='article:section']@content"
      priority = 1
      transform "unescape" {}
    }
    selector {
      kind  = "attr"
      value = "meta[property='og:article:section'], meta[name='og:article:section']@content"
      transform "unescape" {}
    }
  }

  prop "tags" {
    type = "list(string)"
    selector {
      kind     = "attr"
      value    = "meta[property='article:tag'], meta[name='article:tag']@content"
      priority = 1
      transform "unescape" {}
    }
    selector {
      kind  = "attr"
      value = "meta[property='og:article:tag'], meta[name='og:article:tag']@content"
      transform "unescape" {}
    }
  }

  prop "price" {
    type = "number"
    selector {
      kind     = "attr"
      value    = "meta[property='product:price:amount'], meta[name='product:price:amount']@content"
      priority = 1
    }
    selector {
      kind  = "attr"
      value = "meta[property='og:price:amount'], meta[name='og:price:amount']@content"
    }
  }

  prop "currency" {
    selector {
      kind     = "attr"
      value    = "meta[property='product:price:currency'], meta[name='product:price:currency']@content"
      priority = 1
      transform "upper" {}
    }
    selector {
      kind  = "attr"
      value = "meta[property='og:price:currency'], meta[name='og:price:currency']@content"
      transform "upper" {}
    }
  }

  prop "availability" {
    selector {
      kind     = "attr"
      value    = "meta[property='product:availability'], meta[name='product:availability']@content"
      priority = 1
    }
    selector {
      kind  = "attr"
      value = "meta[property='og:availability'], meta[name='og:availability']@content"
    }
  }
}

# The tags of a Twitter card.
extractor "twitter" {
  prop "card" {
    selector {
      kind  = "attr"
      value = "meta[property='twitter:card'], meta[name='twitter:card']@content"
    }
  }

  prop "site" {
    selector {
      kind  = "attr"
      value = "meta[property='twitter:site'], meta[name='twitter:site']@content"
    }
  }

  prop "creator" {
    selector {
      kind  = "attr"
      value = "meta[property='twitter:creator'], meta[name='twitter:creator']@content"
    }
  }

  prop "url" {
    selector {
      kind  = "attr"
      value = "meta[property='twitter:url'], meta[name='twitter:url']@content"
      transform "clean_url" {}
    }
  }

  prop "title" {
    selector {
      kind  = "attr"
      value = "meta[property='twitter:title'], meta[name='twitter:title']@content"
      transform "unescape" {}
    }
  }

  prop "description" {
    selector {
      kind  = "attr"
      value = "meta[property='twitter:description'], meta[name='twitter:description']@content"
      transform "unescape" {}
    }
  }

  prop "image" {
    selector {
      kind     = "attr"
      value    = "meta[property='twitter:image'], meta[name='twitter:image']@content"
      priority = 1
      transform "absolute_url" {}
    }
    selector {
      kind  = "attr"
      value = "meta[property='twitter:image:src'], meta[name='twitter:image:src']@content"
      transform "absolute_url" {}
    }
  }

  prop "image_alt" {
    selector {
      kind  = "attr"
      value = "meta[property='twitter:image:alt'], meta[name='twitter:image:alt']@content"
      transform "unescape" {}
    }
  }

  prop "player" {
    selector {
      kind  = "attr"
      value = "meta[property='twitter:player'], meta[name='twitter:player']@content"
      transform "absolute_url" {}
    }
  }
}

# Who runs the page on Facebook. What it is about is in its Open Graph tags.
extractor "facebook" {
  prop "app_id" {
    selector {
      kind  = "attr"
      value = "meta[property='fb:app_id'], meta[name='fb:app_id']@content"
    }
  }

  prop "admins" {
    type = "list(string)"
    selector {
      kind  = "attr"
      value = "meta[property='fb:admins'], meta[name='fb:admins']@content"
      transform "split" {
        on = ","
      }
    }
  }

  prop "pages" {
    type = "list(string)"
    selector {
      kind  = "attr"
      value = "meta[property='fb:pages'], meta[name='fb:pages']@content"
      transform "split" {
        on = ","
      }
    }
  }

  prop "publisher" {
    selector {
      kind  = "attr"
      value = "meta[property='article:publisher'], meta[name='article:publisher']@content"
    }
  }
}

# The tags that are for search engines. Structured data is for article, person and
# selectors of kind jsonld.
extractor "google" {
  prop "title" {
    selector {
      kind     = "attr"
      value    = "meta[itemprop='name']@content"
      priority = 1
      transform "unescape" {}
    }
    selector {
      kind  = "attr"
      value = "meta[itemprop='headline']@content"
      transform "unescape" {}
    }
  }

  prop "description" {
    selector {
      kind     = "attr"
      value    = "meta[property='description'], meta[name='description']@content"
      priority = 1
      transform "unescape" {}
    }
    selector {
      kind  = "attr"
      value = "meta[itemprop='description']@content"
      transform "unescape" {}
    }
  }

  prop "image" {
    selector {
      kind     = "attr"
      value    = "meta[itemprop='image']@content"
      priority = 1
      transform "absolute_url" {}
    }
    selector {
      kind  = "attr"
      value = "meta[itemprop='thumbnailUrl']@content"
      transform "absolute_url" {}
    }
  }

  prop "published" {
    type = "date"
    selector {
      kind  = "attr"
      value = "meta[itemprop='datePublished']@content"
    }
  }

  prop "modified" {
    type = "date"
    selector {
      kind  = "attr"
      value = "meta[itemprop='dateModified']@content"
    }
  }

  prop "keywords" {
    type = "list(string)"
    selector {
      kind     = "attr"
      value    = "meta[property='news_keywords'], meta[name='news_keywords']@content"
      priority = 1
      transform "split" {
        on = ","
      }
      transform "unescape" {}
    }
    selector {
      kind  = "attr"
      value = "meta[property='keywords'], meta[name='keywords']@content"
      transform "split" {
        on = ","
      }
      transform "unescape" {}
    }
  }

  prop "robots" {
    type = "list(string)"
    selector {
      kind     = "attr"
      value    = "meta[property='googlebot'], meta[name='googlebot']@content"
      priority = 1
      transform "lower" {}
      transform "split" {
        on = ","
      }
    }
    selector {
      kind  = "attr"
      value = "meta[property='robots'], meta[name='robots']@content"
      transform "lower" {}
      transform "split" {
        on = ","
      }
    }
  }

  prop "site_verification" {
    type = "list(string)"
    selector {
      kind  = "attr"
      value = "meta[property='google-site-verification'], meta[name='google-site-verification']@content"
    }
  }
}
