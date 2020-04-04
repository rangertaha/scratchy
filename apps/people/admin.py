from django.contrib import admin

from .models import Person, Address, NationalID, Phone


class PhoneInline(admin.TabularInline):
    model = Phone
    fk_name = "person"


class AddressInline(admin.TabularInline):
    model = Address
    fk_name = "person"

class NationalIDInline(admin.TabularInline):
    model = NationalID
    fk_name = "person"


@admin.register(Person)
class PersonAdmin(admin.ModelAdmin):
    list_display = ('full_name', 'dob')
    actions = ['scan']
    inlines = [
        PhoneInline,
        AddressInline,
        NationalIDInline,
    ]

    def scan(self, request, queryset):
        # queryset.save()
        pass
    scan.short_description = 'Scan the Internet for user\'s information'


@admin.register(Address)
class AddressAdmin(admin.ModelAdmin):
    list_display = ('id', 'name', 'address', 'city', 'state', 'zipcode')


@admin.register(Phone)
class PhoneAdmin(admin.ModelAdmin):
    list_display = ('id', 'type', 'number', 'created', 'updated', 'valid')
